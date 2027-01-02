use super::{
    BUILT_IN, Boards, EditError, OpenError,
    edit::{set_color, set_title},
    parse,
};
use grafene_shared::{Recolor, Rename};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::SystemTime,
};

/// Writes next to the file and renames, so it is never half written
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    // Replace the target of a symlink, not the link
    let path = path.canonicalize()?;
    let temp = path.with_extension("toml.new");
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

pub struct Store {
    path: Option<PathBuf>,
    state: Mutex<State>,
    /// Held while an edit is saved. Separate from `state`, so `get` never waits for the disk
    editing: Mutex<()>,
}

struct State {
    /// `None` forces a reload
    stamp: Option<Stamp>,
    current: Current,
}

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

/// While `error` is set, `boards` is the last valid state
#[derive(Clone)]
pub struct Current {
    pub boards: Arc<Boards>,
    pub error: Option<String>,
}

impl State {
    fn reload(&mut self, path: &Path) {
        // Taken before reading, so a change in between triggers another reload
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
                println!("{} reloaded", path.display());
                self.current = Current {
                    boards: Arc::new(boards),
                    error: None,
                };
            }
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                self.current.error = Some(e.to_string());
            }
        }
    }
}

impl Store {
    pub fn open(path: Option<PathBuf>) -> Result<Self, OpenError> {
        let stamp = path.as_deref().and_then(|p| Stamp::of(p).ok());
        let boards = match &path {
            Some(path) => {
                let text = std::fs::read_to_string(path).map_err(|source| OpenError::Read {
                    path: path.clone(),
                    source,
                })?;
                parse(&text).map_err(|source| OpenError::Invalid {
                    path: path.clone(),
                    source: source.into(),
                })?
            }
            None => parse(BUILT_IN).map_err(OpenError::BuiltIn)?,
        };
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

    /// Waits for the disk, do not call from async code
    fn edit(
        &self,
        change: impl FnOnce(&str) -> Result<String, EditError>,
    ) -> Result<(), EditError> {
        let path = self.path.as_ref().ok_or(EditError::ReadOnly)?;
        let _editing = self.editing.lock().unwrap_or_else(|e| e.into_inner());
        let failed = |e: std::io::Error| {
            eprintln!("{}: {e}", path.display());
            EditError::Storage(e)
        };
        let text = std::fs::read_to_string(path).map_err(failed)?;
        replace(path, &change(&text)?).map_err(failed)
    }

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
    fn rename_saves() {
        let path = std::env::temp_dir().join(format!("grafene-name-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        let old = store.get().boards.list[0].rows[0].panels[1]
            .layout
            .title
            .clone();
        let change = Rename {
            target: Target::Panel { row: 0, index: 1 },
            old: old.to_string(),
            new: "Renamed".into(),
        };
        store.rename("uebersicht", &change).unwrap();
        let Current { boards, error } = store.get();
        assert!(*boards.list[0].rows[0].panels[1].layout.title == *"Renamed" && error.is_none());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            saved.replacen("title = \"Renamed\"", &format!("title = \"{old}\""), 1),
            BUILT_IN
        );
        assert!(!path.with_extension("toml.new").exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn concurrent_renames() {
        let path = std::env::temp_dir().join(format!("grafene-many-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        let boards = store.get().boards;
        std::thread::scope(|scope| {
            for board in &boards.list {
                let change = Rename {
                    target: Target::Dashboard,
                    old: board.title.to_string(),
                    new: format!("New {}", board.uid),
                };
                let store = &store;
                scope.spawn(move || store.rename(&board.uid, &change).unwrap());
            }
        });
        for board in &store.get().boards.list {
            assert_eq!(*board.title, format!("New {}", board.uid));
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn reloads() {
        let path = std::env::temp_dir().join(format!("grafene-test-{}.toml", std::process::id()));
        std::fs::write(&path, BUILT_IN).unwrap();
        let store = Store::open(Some(path.clone())).unwrap();
        std::fs::write(&path, "broken").unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list.len() == 5 && error.is_some());
        std::fs::write(&path, BUILT_IN.replacen("title = \"", "title = \"New", 1)).unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list[0].title.starts_with("New") && error.is_none());
        std::fs::remove_file(&path).unwrap();
        let Current { boards, error } = store.get();
        assert!(boards.list[0].title.starts_with("New") && error.is_some());
    }

    #[test]
    fn built_in_is_read_only() {
        let change = Rename {
            target: Target::Dashboard,
            old: "DNS".into(),
            new: "New".into(),
        };
        let store = Store::open(None).unwrap();
        assert!(!store.editable());
        let result = store.rename("dns", &change);
        assert!(matches!(result, Err(EditError::ReadOnly)));
    }
}
