use super::*;
use crate::free_access::{Change, Level, Reply};

impl App {
    pub(super) fn playlist_access(&mut self, id: String, change: Change) {
        if !self.free_web_player() || !self.network_reachable {
            return;
        }
        let Some(page) = self.playlist_pages.get_mut(&id) else {
            return;
        };
        let state = &mut page.access;
        if state.pending.is_some() {
            return;
        }
        let before = state.data.clone();
        if change != Change::Read && !state.data.as_mut().is_some_and(|data| data.apply(&change)) {
            return;
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        state.pending = Some((self.load_generation, before));
        state.failed = false;
        self.backend.api(ApiRequest::PlaylistAccess {
            id,
            generation: self.load_generation,
            change,
        });
    }

    pub(super) fn receive_access(
        &mut self,
        id: String,
        generation: u64,
        result: Result<Reply, crate::api::ApiError>,
    ) {
        let Some(page) = self.playlist_pages.get_mut(&id) else {
            return;
        };
        let state = &mut page.access;
        let Some((_, before)) = state.pending.take_if(|(g, _)| *g == generation) else {
            return;
        };
        match result {
            Ok((data, invitation)) => {
                if let Some(invitation) = invitation {
                    self.actions.push(Action::CopyInvitation(invitation));
                }
                let hidden = data.base == Level::Blocked
                    && before.is_some_and(|old| old.base != Level::Blocked);
                state.data = Some(data);
                if hidden {
                    if let Some(list) = page.playlist.get_mut() {
                        list.public = Some(false);
                    }
                    if let Some(list) = self
                        .library
                        .playlists
                        .get_mut()
                        .and_then(|lists| lists.iter_mut().find(|list| list.id == id))
                    {
                        list.public = Some(false);
                    }
                }
            }
            Err(_) => {
                state.data = before;
                state.failed = true;
                if !matches!(&self.dialog, Some(Dialog::SharedWith(open)) if open == &id) {
                    self.toast_error(gettext(self.locale, "Could not update playlist access."));
                }
            }
        }
    }
}
