//! The editable playlist footer, rendered only when the user reaches it.
use crate::api::models::{PlayableItem, Playlist};
use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Loadable, PlaylistPage};
use crate::theme::{self, Icon};

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, playlist: &Playlist, page: &PlaylistPage) {
    if !app.free_web_player()
        || !app.can_edit_playlist(playlist)
        || !page.items.is_complete()
        || !page.filter.is_empty()
    {
        return;
    }
    let title = gettext(app.locale, "Recommended songs");
    let get = || Action::RequestRecommendedSongs(playlist.id.clone());
    let heading = ui.heading(title.as_ref());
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
                    ui.horizontal(|ui| {
                        super::widgets::cover(
                            ui,
                            &app.palette,
                            t.image(64),
                            36.0,
                            4.0,
                            Icon::Music,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::pill_button(
                                ui,
                                &app.palette,
                                &gettext(app.locale, "Add to playlist"),
                                false,
                            )
                            .clicked()
                            {
                                app.actions.push(Action::AddToPlaylist {
                                    playlist_id: playlist.id.clone(),
                                    playlist_name: playlist.name.clone(),
                                    items: vec![PlayableItem::Track(t.clone())],
                                });
                            }
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                theme::text(ui, &t.name, theme::semibold(14.0), app.palette.text);
                                theme::subtle(ui, &app.palette, &t.artist_names());
                            });
                        });
                    });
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
