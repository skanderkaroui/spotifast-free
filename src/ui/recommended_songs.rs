//! The editable playlist footer, rendered only when the user reaches it.
use crate::api::models::{PlayableItem, Playlist};
use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Loadable, PlaylistPage};
use crate::theme;

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, playlist: &Playlist, page: &PlaylistPage) {
    let title = gettext(app.locale, "Recommended songs");
    let get = || Action::RequestRecommendedSongs(playlist.id.clone());
    let heading = theme::section_title(ui, &app.palette, &title);
    if matches!(page.recommended, Loadable::NotLoaded)
        && ui.is_rect_visible(heading.rect)
        && app.network_reachable
    {
        app.actions.push(get());
    }
    match &page.recommended {
        Loadable::NotLoaded | Loadable::Loading => {
            ui.spinner();
        }
        Loadable::Failed(_) => {
            ui.label(gettext(app.locale, "Could not load recommended songs."));
        }
        Loadable::Loaded(tracks) => {
            let owned: std::collections::HashSet<_> = page
                .items
                .items
                .iter()
                .filter_map(|i| i.playable().map(PlayableItem::uri))
                .collect();
            let mut rows = tracks
                .iter()
                .filter(|t| {
                    !owned.contains(t.uri.as_str()) && !page.local_additions.contains(&t.uri)
                })
                .take(10)
                .peekable();
            if rows.peek().is_none() {
                ui.label(gettext(app.locale, "No recommended songs."));
            }
            for t in rows {
                ui.push_id(&t.uri, |ui| {
                    if super::curation::add_row(
                        app,
                        ui,
                        t.image(64),
                        &t.name,
                        &t.artist_names(),
                        t.album.as_ref().map(|album| album.name.as_str()),
                    ) {
                        app.actions.push(Action::AddToPlaylist {
                            playlist_id: playlist.id.clone(),
                            playlist_name: playlist.name.clone(),
                            items: vec![PlayableItem::Track(t.clone())],
                        });
                    }
                });
            }
        }
    }
    if !matches!(page.recommended, Loadable::NotLoaded | Loadable::Loading)
        && ui
            .add_enabled(
                page.recommendations_pending.is_none() && app.network_reachable,
                egui::Button::new(gettext(app.locale, "Refresh")),
            )
            .clicked()
    {
        app.actions.push(get());
    }
}
