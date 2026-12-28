use super::*;

impl App {
    pub(super) fn copy_playlist(&mut self, id: String, destination: Option<String>) {
        if !self.free_web_player() || !self.network_reachable || destination.as_ref() == Some(&id) {
            return;
        }
        let Some(page) = self.playlist_pages.get_mut(&id) else {
            return;
        };
        if page.copy_pending.is_some() || page.playlist.get().is_none() {
            return;
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        page.copy_pending = Some((generation, destination));
        self.backend
            .api(ApiRequest::CopyPlaylist { id, generation });
    }

    pub(super) fn receive_playlist_copy(
        &mut self,
        id: String,
        generation: u64,
        result: Result<Vec<PlayableItem>, crate::api::ApiError>,
    ) {
        let Some(page) = self.playlist_pages.get_mut(&id) else {
            return;
        };
        let Some((_, destination)) = page.copy_pending.take_if(|(g, _)| *g == generation) else {
            return;
        };
        let name = page
            .playlist
            .get()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let error = gettext(self.locale, "Couldn't copy the playlist. Try again.");
        let Ok(items) = result else {
            self.toast_error(error);
            return;
        };
        if !self.free_web_player() || !self.network_reachable || items.is_empty() {
            self.toast_error(error);
            return;
        }
        if let Some(target) = destination {
            let Some((id, name)) = self
                .editable_playlists()
                .into_iter()
                .find(|(id, _)| id == &target)
            else {
                self.toast_error(error);
                return;
            };
            self.request_playlist_add(id, name, items, None);
        } else if self.dialog.is_none() {
            self.dialog = Some(Dialog::CreatePlaylist {
                name,
                public: false,
                add_uris: items.iter().map(|item| item.uri().to_owned()).collect(),
            });
        } else {
            self.toast_error(error);
        }
    }
}
