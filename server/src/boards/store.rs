//! Haelt die Dashboards aktuell und speichert Aenderungen an der Datei.
use super::{
    BUILT_IN, Boards, EditError,
    edit::{set_color, set_title},
    parse,
};
use grafene_shared::{Recolor, Rename};
use std::{
    borrow::Cow,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::SystemTime,
};

/// Erst daneben schreiben, dann ersetzen: So ist die Datei nie halb geschrieben
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    // Bei einem Symlink das Ziel ersetzen, nicht den Link
    let path = path.canonicalize()?;
    let temp = path.with_extension("toml.neu");
    let write = || {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.set_permissions(std::fs::metadata(&path)?.permissions())?;
        file.sync_all()
    };
    let result = write().and_then(|()| std::fs::rename(&temp, &path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Haelt den letzten gueltigen Stand und liest die Datei neu ein, wenn sie sich geaendert hat
pub struct Store {
    path: Option<PathBuf>,
    state: Mutex<State>,
    /// Belegt, solange eine Aenderung gespeichert wird. Getrennt von `state`, damit `get` nicht
    /// auf die Festplatte warten muss
    editing: Mutex<()>,
}

struct State {
    /// None, wenn die Datei beim naechsten Mal auf jeden Fall gelesen werden soll
    stamp: Option<Stamp>,
    current: Current,
}

/// Zeigt eine Aenderung an der Datei, ohne sie zu lesen
#[derive(PartialEq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

impl Stamp {
    fn of(path: &Path) -> std::io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        Ok(Self {
            modified: meta.modified()?,
            len: meta.len(),
        })
    }
}

/// Aktuelle Dashboards und, falls die Datei gerade kaputt ist, der Grund
#[derive(Clone)]
pub struct Current {
    pub boards: Arc<Boards>,
    pub error: Option<String>,
}

impl State {
    fn reload(&mut self, path: &Path) {
        // Vor dem Lesen: Aendert sich die Datei dazwischen, wird sie beim naechsten Mal neu gelesen
        let stamp = Stamp::of(path);
        if let Ok(stamp) = &stamp
            && self.stamp.as_ref() == Some(stamp)
        {
            return;
        }
        let text = match stamp.and_then(|stamp| {
            self.stamp = Some(stamp);
            std::fs::read_to_string(path)
        }) {
            Ok(text) => text,
            Err(e) => {
                self.stamp = None;
                self.current.error = Some(format!("{}: {e}", path.display()));
                return;
            }
        };
        match parse(&text) {
            Ok(boards) => {
                println!("{} neu geladen", path.display());
                self.current = Current {
                    boards: Arc::new(boards),
                    error: None,
                };
            }
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                self.current.error = Some(e);
            }
        }
    }
}

impl Store {
    pub fn open(path: Option<PathBuf>) -> Result<Self, String> {
        let stamp = path.as_deref().and_then(|p| Stamp::of(p).ok());
        let text = match &path {
            Some(p) => std::fs::read_to_string(p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .into(),
            None => Cow::Borrowed(BUILT_IN),
        };
        let boards = parse(&text).map_err(|e| match &path {
            Some(p) => format!("{}: {e}", p.display()),
            None => e,
        })?;
        Ok(Self {
            path,
            state: Mutex::new(State {
                stamp,
                current: Current {
                    boards: Arc::new(boards),
                    error: None,
                },
            }),
            editing: Mutex::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub const fn editable(&self) -> bool {
        self.path.is_some()
    }

    pub fn rename(&self, uid: &str, change: &Rename) -> Result<(), EditError> {
        self.edit(|text| set_title(text, uid, change))
    }

    pub fn recolor(&self, uid: &str, change: &Recolor) -> Result<(), EditError> {
        self.edit(|text| set_color(text, uid, change))
    }

    /// Wartet auf die Festplatte, deshalb nicht direkt aus async aufrufen
    fn edit(
        &self,
        change: impl FnOnce(&str) -> Result<String, EditError>,
    ) -> Result<(), EditError> {
        let path = self.path.as_ref().ok_or(EditError::ReadOnly)?;
        // Gesperrt bis zum Schluss, damit sich zwei Aenderungen nicht ueberschreiben
        let _editing = self.editing.lock().unwrap_or_else(|e| e.into_inner());
        let failed = |e: std::io::Error| {
            eprintln!("{}: {e}", path.display());
            EditError::Storage(e)
        };
        let text = std::fs::read_to_string(path).map_err(failed)?;
        replace(path, &change(&text)?).map_err(failed)
    }

    /// Liest die Datei neu ein, wenn sie sich geaendert hat
    pub fn get(&self) -> Current {
        let mut state = self.lock();
        if let Some(path) = &self.path {
            state.reload(path);
        }
        state.current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::Target;

    #[test]
    fn umbenennen_speichert() {
        let path = std::env::temp_dir().join(format!("grafene-name-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        let old = store.get().boards.list[0].rows[0].panels[1].title.clone();
        let change = Rename {
            target: Target::Panel { row: 0, index: 1 },
            old: old.to_string(),
            new: "Umbenannt".into(),
        };
        store.rename("uebersicht", &change).unwrap();
        let Current { boards, error } = store.get();
        assert!(*boards.list[0].rows[0].panels[1].title == *"Umbenannt" && error.is_none());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            saved.replacen("title = \"Umbenannt\"", &format!("title = \"{old}\""), 1),
            BUILT_IN
        );
        assert!(!path.with_extension("toml.neu").exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn gleichzeitig_umbenennen() {
        let path = std::env::temp_dir().join(format!("grafene-viele-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        let boards = store.get().boards;
        std::thread::scope(|scope| {
            for board in &boards.list {
                let change = Rename {
                    target: Target::Dashboard,
                    old: board.title.to_string(),
                    new: format!("Neu {}", board.uid),
                };
                let store = &store;
                scope.spawn(move || store.rename(&board.uid, &change).unwrap());
            }
        });
        // Keine Aenderung hat eine andere ueberschrieben
        for board in &store.get().boards.list {
            assert_eq!(*board.title, format!("Neu {}", board.uid));
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn neu_laden() {
        let path = std::env::temp_dir().join(format!("grafene-test-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        std::fs::write(&path, "kaputt").unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list.len() == 5 && error.is_some());
        std::fs::write(&path, BUILT_IN.replacen("title = \"", "title = \"Neu", 1)).unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list[0].title.starts_with("Neu") && error.is_none());
        std::fs::remove_file(&path).unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list[0].title.starts_with("Neu") && error.is_some());
    }

    #[test]
    fn eingebaute_bleiben() {
        let change = Rename {
            target: Target::Dashboard,
            old: "DNS".into(),
            new: "Neu".into(),
        };
        let store = Store::open(None).unwrap();
        assert!(!store.editable());
        let result = store.rename("dns", &change);
        assert!(matches!(result, Err(EditError::ReadOnly)));
    }
}
