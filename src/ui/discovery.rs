//! Free discovery uses the same cover cards and menus as the native catalog.
use super::widgets;
use crate::{
    app::App,
    discovery::{Card, Kind, View},
    i18n::gettext,
    model::{Action, Page},
    theme,
};
fn open(view: View) -> Action {
    Action::Open(Page::Discover(view))
}
fn card_action(c: &Card) -> Option<Action> {
    let mut parts = c.uri.strip_prefix("spotify:")?.split(':');
    let kind = parts.next()?;
    let id = parts.next()?;
    if parts.next().is_some()
        || id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return None;
    }
    match kind {
        "genre" | "page" => Some(open(View::Genre(c.uri.clone()))),
        "user" | "author" => Some(Action::OpenUrl(format!(
            "https://open.spotify.com/{kind}/{id}"
        ))),
        "show" if c.kind == "Audiobook" => Some(Action::OpenUrl(format!(
            "https://open.spotify.com/show/{id}"
        ))),
        "track" | "episode" => Some(Action::OpenLink(c.uri.clone())),
        _ => Page::from_uri(&c.uri).map(Action::Open),
    }
}
fn show_card(app: &mut App, ui: &mut egui::Ui, c: &Card) {
    let playable = matches!(
        c.kind.as_str(),
        "Track" | "Album" | "Artist" | "Playlist" | "Podcast"
    );
    let cover = widgets::CardCover {
        circular: matches!(c.kind.as_str(), "Artist" | "User" | "AuthorV2"),
        playable,
        playing: false,
    };
    let r = widgets::card(ui, app, c.image.as_deref(), &c.title, &c.subtitle, cover);
    if r.play {
        if c.kind == "Track" {
            app.actions.push(Action::PlayUris {
                uris: vec![c.uri.clone()],
                index: 0,
            })
        } else {
            app.actions.push(Action::PlayContext {
                uri: c.uri.clone(),
                offset_uri: None,
                offset_index: None,
            })
        }
    } else if r.clicked
        && let Some(a) = card_action(c)
    {
        app.actions.push(a)
    }
    fastframe_ui::Menu::new()
        .id(ui.make_persistent_id(("discovery-card", &c.uri)))
        .show_context(&r.response, |ui| {
            if let Some(item) = c.item.as_deref() {
                widgets::item_menu(ui, app, item, None, None)
            } else if playable {
                widgets::context_menu_items(ui, app, &c.uri, &c.title, None)
            } else if widgets::menu_item(ui, &app.palette, None, &gettext(app.locale, "Copy link"))
            {
                app.actions.push(Action::CopyLink(c.uri.clone()));
            }
        });
}
pub fn show(app: &mut App, ui: &mut egui::Ui, view: View) {
    let palette = app.palette;
    let locale = app.locale;
    if !app.free_web_player() {
        return;
    }
    if !app.network_reachable {
        theme::section_title(ui, &palette, &gettext(locale, "You're offline"));
        return;
    }
    if let View::Search(term, kind) = &view {
        let chips = app
            .discovery
            .search_chips
            .as_ref()
            .filter(|(q, _)| q == term)
            .map(|(_, c)| c.as_slice())
            .unwrap_or(&[Kind::All]);
        let labels: Vec<_> = chips.iter().map(|k| (*k, k.label(locale))).collect();
        let opts: Vec<_> = labels.iter().map(|(k, l)| (*k, l.as_ref())).collect();
        if let Some(k) = widgets::chips(ui, &palette, &opts, *kind) {
            app.actions.push(open(View::Search(term.clone(), k)));
        }
    } else if view == View::Browse {
        if ui
            .button(gettext(locale, "Recent searches").as_ref())
            .clicked()
        {
            app.actions.push(open(View::RecentSearches));
        }
    } else if view == View::RecentSearches {
        theme::section_title(ui, &palette, &gettext(locale, "Recent searches"));
    }
    if app.discovery.view.as_ref() != Some(&view) {
        app.actions.push(Action::ReadDiscovery(view, 0));
        widgets::loading_row(ui, &palette, locale);
        return;
    }
    if let Some(error) = app.discovery.error.clone() {
        widgets::error_row(ui, app, &error, None);
        if ui.button(gettext(locale, "Retry").as_ref()).clicked() {
            let off = app
                .discovery
                .sheet
                .as_ref()
                .and_then(|s| s.next)
                .unwrap_or(0);
            app.actions.push(Action::ReadDiscovery(view.clone(), off));
        }
    }
    if let Some(sheet) = app.discovery.sheet.clone() {
        if !sheet.title.is_empty() {
            theme::section_title(ui, &palette, &sheet.title);
        }
        for section in &sheet.sections {
            if section.cards.is_empty() {
                continue;
            }
            let title = if let Some(View::Search(_, kind)) = &section.more {
                kind.label(locale).into_owned()
            } else {
                section.title.clone()
            };
            if !title.is_empty() {
                ui.horizontal(|ui| {
                    theme::section_title(ui, &palette, &title);
                    if let Some(v) = &section.more
                        && ui.button(gettext(locale, "Show all").as_ref()).clicked()
                    {
                        app.actions.push(open(v.clone()))
                    }
                });
            }
            widgets::grid(ui, |ui| {
                for c in &section.cards {
                    ui.push_id(&c.uri, |ui| show_card(app, ui, c));
                }
            });
        }
        if sheet.sections.iter().all(|s| s.cards.is_empty()) {
            theme::section_title(ui, &palette, &gettext(locale, "No results"));
        }
        if let Some(offset) = sheet.next
            && app.discovery.pending.is_none()
            && app.discovery.error.is_none()
        {
            let control = ui.button(gettext(locale, "Load more").as_ref());
            if control.clicked() || ui.clip_rect().expand(120.).intersects(control.rect) {
                app.actions.push(Action::ReadDiscovery(view, offset))
            }
        }
    }
    if app.discovery.pending.is_some() {
        widgets::loading_row(ui, &palette, locale);
    }
}
