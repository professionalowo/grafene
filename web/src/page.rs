use crate::{View, error::RequestError};
use gloo_net::http::Request;
use grafene_shared::{Board, BoardInfo, Row};
use leptos::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Page {
    pub boards: RwSignal<Vec<BoardInfo>>,
    pub board: RwSignal<Option<Board>>,
    pub refresh: Callback<()>,
    pub view: RwSignal<View>,
}

impl Page {
    /// `refresh` also discards a running request with the old state
    pub async fn save(self, url: &str, change: &impl serde::Serialize) -> Result<(), RequestError> {
        let result = match Request::put(url).json(change) {
            Ok(request) => request.send().await,
            Err(e) => Err(e),
        };
        match result {
            Ok(r) if r.status() == 204 => Ok(()),
            Ok(r) if r.status() == 401 => {
                self.view.set(View::Login);
                Err(RequestError::LoggedOut)
            }
            Ok(r) if matches!(r.status(), 403 | 409 | 422 | 500) => Err(r
                .text()
                .await
                .map_or(RequestError::NotSaved, RequestError::Rejected)),
            Ok(r) => Err(RequestError::Status(r.status())),
            Err(_) => Err(RequestError::Unreachable),
        }
    }

    /// Also changes the layout in `boards`, which is shown when returning to this board
    pub fn edit_rows(self, edit: impl Fn(&mut [Row])) {
        let uid = self.uid().get_untracked();
        self.boards.update(|boards| {
            if let Some(b) = boards.iter_mut().find(|b| b.uid == uid) {
                edit(&mut b.rows);
            }
        });
        self.board.update(|b| {
            if let Some(b) = b {
                edit(&mut b.rows);
            }
        });
    }

    pub fn editable(self) -> Memo<bool> {
        let board = self.board;
        Memo::new(move |_| board.with(|b| b.as_ref().is_some_and(|b| b.editable)))
    }

    pub fn uid(self) -> Signal<Arc<str>> {
        let board = self.board;
        Signal::derive(move || {
            board.with(|b| b.as_ref().map(|b| b.uid.clone()).unwrap_or_default())
        })
    }
}
