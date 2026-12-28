use crate::api::models::Playlist;
use crate::app::App;
use crate::free_curation::{Action as Curate, Query};
use crate::i18n::gettext;
use crate::model::{Action, PlaylistPage};
use crate::theme::{self, Icon};

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, playlist: &Playlist, page: &PlaylistPage) {
    if !app.free_web_player()
        || !app.can_edit_playlist(playlist)
        || !page.items.is_complete()
        || !page.filter.is_empty()
    {
        return;
    }
    let state = &page.curation;
    let locale = app.locale;
    let act = |action| Action::Curate(playlist.id.clone(), action);
    ui.add_enabled_ui(app.network_reachable, |ui| {
        egui::CollapsingHeader::new(gettext(locale, "Find more"))
            .id_salt(("find-more", &playlist.id))
            .default_open(page.items.items.is_empty() || !state.text.is_empty())
            .show(ui, |ui| {
                let mut text = state.text.clone();
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text(gettext(locale, "Search"))
                        .desired_width(300.0),
                );
                if edit.changed() {
                    app.actions.push(act(Curate::Edit(text)));
                    ui.ctx().request_repaint();
                    return;
                }
                if let Some(due) = state.due {
                    let delay = due.saturating_duration_since(std::time::Instant::now());
                    if delay.is_zero() && app.network_reachable {
                        app.actions
                            .push(act(Curate::Load(Query::Search(text.trim().into()))));
                    } else if !delay.is_zero() {
                        ui.ctx().request_repaint_after(delay);
                    }
                    return;
                }
                if state.stack.len() > 1 && ui.button(gettext(locale, "Back")).clicked() {
                    app.actions.push(act(Curate::Back));
                    return;
                }
                if state.pending.is_some() {
                    ui.spinner();
                    return;
                }
                if let Some(query) = &state.failed
                    && ui.button(gettext(locale, "Retry")).clicked()
                {
                    app.actions.push(act(Curate::Load(query.clone())));
                }
                let Some(result) = state.stack.last() else {
                    return;
                };
                if result.items.is_empty() && result.links.is_empty() {
                    ui.weak(gettext(locale, "No matches."));
                }
                for artist in [true, false] {
                    let mut links = result
                        .links
                        .iter()
                        .filter(|(_, q)| matches!(q, Query::Artist(..)) == artist)
                        .peekable();
                    if links.peek().is_some() {
                        let label = if artist {
                            gettext(locale, "Artists")
                        } else {
                            gettext(locale, "Albums")
                        };
                        ui.collapsing(label, |ui| {
                            for (name, query) in links {
                                if ui.link(name).clicked() {
                                    app.actions.push(act(Curate::Load(query.clone())));
                                }
                            }
                        });
                    }
                }
                for songs in [true, false] {
                    let mut items = result
                        .items
                        .iter()
                        .filter(|item| item.is_track() == songs)
                        .peekable();
                    if items.peek().is_none() {
                        continue;
                    }
                    ui.strong(if songs {
                        gettext(locale, "Songs")
                    } else {
                        gettext(locale, "Episodes")
                    });
                    for (i, item) in items.enumerate() {
                        ui.push_id((item.uri(), i), |ui| {
                            ui.horizontal(|ui| {
                                super::widgets::cover(
                                    ui,
                                    &app.palette,
                                    item.image(64),
                                    36.0,
                                    4.0,
                                    Icon::Music,
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::pill_button(
                                            ui,
                                            &app.palette,
                                            &gettext(locale, "Add to playlist"),
                                            false,
                                        )
                                        .clicked()
                                        {
                                            app.actions.push(Action::AddToPlaylist {
                                                playlist_id: playlist.id.clone(),
                                                playlist_name: playlist.name.clone(),
                                                items: vec![item.clone()],
                                            });
                                        }
                                        ui.with_layout(
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                ui.add(egui::Label::new(item.name()).truncate());
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(item.subtitle()).weak(),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                    },
                                );
                            })
                        });
                    }
                }
                if state.failed.is_none()
                    && let Some(more) = &result.more
                    && ui.button(gettext(locale, "Load more")).clicked()
                {
                    app.actions.push(act(Curate::Load(more.clone())));
                }
            });
    });
}
