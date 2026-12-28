use crate::app::App;
use crate::free_artist::Overview;
use crate::free_details::{Events, View};
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::theme;

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, overview: &Overview) {
    let locale = app.locale;
    let palette = app.palette;
    if !overview.biography.trim().is_empty() {
        ui.add_space(16.0);
        ui.collapsing(gettext(locale, "About the artist"), |ui| {
            ui.label(&overview.biography);
        });
    }
    for (key, title, rows) in [
        (
            "artist-playlists",
            gettext(locale, "Artist playlists"),
            &overview.playlists,
        ),
        (
            "artist-featuring",
            gettext(locale, "Featuring"),
            &overview.featuring,
        ),
        (
            "artist-discovered",
            gettext(locale, "Discovered on"),
            &overview.discovered,
        ),
    ] {
        if !rows.is_empty() {
            ui.add_space(16.0);
            super::widgets::shelf(ui, &palette, locale, key, &title, |ui| {
                super::home::playlist_cards(app, ui, key, rows)
            });
        }
    }
    goods(app, ui, overview);
}

pub(super) fn goods(app: &mut App, ui: &mut egui::Ui, overview: &Overview) {
    let locale = app.locale;
    let palette = app.palette;
    if !overview.concerts.is_empty() {
        ui.add_space(16.0);
        theme::section_title(ui, &palette, &gettext(locale, "On tour"));
        for (label, id) in &overview.concerts {
            if ui.link(label).clicked() {
                app.actions
                    .push(Action::Open(Page::Details(View::Events(Events::Concert(
                        id.clone(),
                    )))));
            }
        }
    }
    if !overview.merch.is_empty() {
        ui.add_space(16.0);
        theme::section_title(ui, &palette, &gettext(locale, "Merch"));
        for (label, url) in &overview.merch {
            if ui.link(label).clicked() {
                app.actions.push(Action::OpenUrl(url.clone()));
            }
        }
    }
}
