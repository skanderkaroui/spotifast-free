//! Find more replaces its own trigger between the playlist and recommendations.
use crate::api::models::{PlayableItem, Playlist};
use crate::app::App;
use crate::free_curation::{Action as Curate, Query, State};
use crate::i18n::gettext;
use crate::model::{Action, PlaylistPage};
use crate::theme::{self, Icon};

// Focus changes once on opening and dismissal, not when new results arrive.
#[derive(Clone, Copy)]
enum Panel {
    Closed,
    Opening,
    Open,
    Closing,
}

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, playlist: &Playlist, page: &PlaylistPage) {
    ui.add_space(12.0);
    ui.push_id(("find-more", &playlist.id), |ui| {
        let id = ui.make_persistent_id("panel");
        let panel = ui.data_mut(|data| {
            *data.get_temp_mut_or_insert_with(id, || {
                if !page.curation.text.is_empty() {
                    Panel::Opening
                } else if page.items.items.is_empty() {
                    Panel::Open
                } else {
                    Panel::Closed
                }
            })
        });
        if matches!(panel, Panel::Closed | Panel::Closing) {
            ui.add_enabled_ui(app.network_reachable, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 28.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let link = theme::link(
                            ui,
                            gettext(app.locale, "Find more"),
                            theme::semibold(14.0),
                            app.palette.text,
                        );
                        if matches!(panel, Panel::Closing) {
                            link.request_focus();
                            ui.data_mut(|data| data.insert_temp(id, Panel::Closed));
                        }
                        if link.clicked() {
                            ui.data_mut(|data| data.insert_temp(id, Panel::Opening));
                            ui.ctx().request_repaint();
                        }
                    },
                );
            });
            return;
        }
        let locale = app.locale;
        let palette = app.palette;
        let close = ui
            .horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = theme::icon_button(
                        ui,
                        Icon::X,
                        20.0,
                        palette.secondary,
                        palette.text,
                        &gettext(locale, "Close"),
                    );
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        theme::section_title(
                            ui,
                            &palette,
                            &gettext(locale, "Let's find something for your playlist"),
                        );
                    });
                    close
                })
                .inner
            })
            .inner;
        let mut text = page.curation.text.clone();
        let field = id.with("query");
        if matches!(panel, Panel::Opening) {
            ui.memory_mut(|memory| memory.request_focus(field));
            ui.data_mut(|data| data.insert_temp(id, Panel::Open));
        }
        let edit = ui
            .add_enabled_ui(app.network_reachable, |ui| {
                let width = ui.available_width().min(380.0);
                super::widgets::search_field(
                    ui,
                    &palette,
                    locale,
                    field,
                    &mut text,
                    &gettext(locale, "Search"),
                    width,
                )
            })
            .inner;
        if matches!(panel, Panel::Opening) {
            edit.scroll_to_me(None);
        }
        let escape = app.dialog.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && (edit.has_focus() || edit.lost_focus() || close.has_focus() || close.lost_focus())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close.clicked() || escape {
            ui.data_mut(|data| data.insert_temp(id, Panel::Closing));
            app.actions.push(Action::Curate(
                playlist.id.clone(),
                Curate::Edit(String::new()),
            ));
            ui.ctx().request_repaint();
        } else if text != page.curation.text {
            // The native field's clear button also edits the buffer.
            app.actions
                .push(Action::Curate(playlist.id.clone(), Curate::Edit(text)));
            ui.ctx().request_repaint();
        } else {
            ui.add_enabled_ui(app.network_reachable, |ui| {
                results(app, ui, playlist, &page.curation)
            });
        }
    });
    ui.add_space(14.0);
}

fn results(app: &mut App, ui: &mut egui::Ui, playlist: &Playlist, state: &State) {
    let locale = app.locale;
    let act = |action| Action::Curate(playlist.id.clone(), action);
    if let Some(due) = state.due {
        let delay = due.saturating_duration_since(std::time::Instant::now());
        if delay.is_zero() && app.network_reachable {
            app.actions
                .push(act(Curate::Load(Query::Search(state.text.trim().into()))));
        } else if !delay.is_zero() {
            ui.ctx().request_repaint_after(delay);
        }
        return;
    }
    if state.stack.len() > 1
        && theme::soft_button(ui, &app.palette, None, &gettext(locale, "Back"), false).clicked()
    {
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
    ui.add_space(6.0);
    let mut episodes = false;
    for (i, item) in result.items.iter().enumerate() {
        let album = match item {
            PlayableItem::Track(track) => track.album.as_ref().map(|album| album.name.as_str()),
            PlayableItem::Episode(_) => {
                if !episodes {
                    ui.strong(gettext(locale, "Episodes"));
                    episodes = true;
                }
                None
            }
        };
        ui.push_id((item.uri(), i), |ui| {
            if add_row(
                app,
                ui,
                item.image(64),
                item.name(),
                &item.subtitle(),
                album,
            ) {
                app.actions.push(Action::AddToPlaylist {
                    playlist_id: playlist.id.clone(),
                    playlist_name: playlist.name.clone(),
                    items: vec![item.clone()],
                });
            }
        });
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
                    if theme::link(ui, name, theme::semibold(14.0), app.palette.text).clicked() {
                        app.actions.push(act(Curate::Load(query.clone())));
                    }
                }
            });
        }
    }
    if state.failed.is_none()
        && let Some(more) = &result.more
        && ui.button(gettext(locale, "Load more")).clicked()
    {
        app.actions.push(act(Curate::Load(more.clone())));
    }
}

/// Search and recommendations add directly to this playlist, not through the picker.
pub(super) fn add_row(
    app: &App,
    ui: &mut egui::Ui,
    image: Option<&str>,
    name: &str,
    subtitle: &str,
    album: Option<&str>,
) -> bool {
    let palette = app.palette;
    ui.horizontal(|ui| {
        super::widgets::cover(ui, &palette, image, 36.0, 4.0, Icon::Music);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let add = theme::pill_button(ui, &palette, &gettext(app.locale, "Add"), false);
            if let Some(album) = album
                && ui.available_width() >= 440.0
            {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width() * 0.4, 36.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        theme::subtle(ui, &palette, album);
                    },
                );
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                theme::text(ui, name, theme::semibold(14.0), palette.text);
                theme::subtle(ui, &palette, subtitle);
            });
            add.clicked()
        })
        .inner
    })
    .inner
}
