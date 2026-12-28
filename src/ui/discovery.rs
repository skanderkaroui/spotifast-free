//! Free discovery uses the same cover cards and menus as the native catalog.
use super::widgets;
use crate::{
    app::App,
    discovery::{Card, Kind, View},
    free_details::{Events, View as Details},
    i18n::gettext,
    model::{Action, Page},
    theme,
};
fn open(view: View) -> Action {
    Action::Open(Page::Discover(view))
}
fn card_action(uri: &str) -> Option<Action> {
    if uri == "spotify:concerts" {
        return Some(Action::Open(Page::Details(Details::Events(
            Events::Cities(String::new()),
        ))));
    }
    let mut parts = uri.strip_prefix("spotify:")?.split(':');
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
        "genre" | "page" => Some(open(View::Genre(uri.into()))),
        "user" if crate::free_profiles::valid_user(id) => Some(Action::Open(Page::Profile(
            id.into(),
            crate::free_profiles::Tab::Overview,
        ))),
        "author" => Some(Action::OpenUrl(format!(
            "https://open.spotify.com/author/{id}"
        ))),
        "track" | "episode" => Some(Action::OpenLink(uri.into())),
        _ => Page::from_uri(uri).map(Action::Open),
    }
}
fn browse_tiles(app: &mut App, ui: &mut egui::Ui, cards: &[Card]) {
    let gap = widgets::CARD_GAP;
    let room = ui.available_width();
    let columns = (((room + gap) / (170.0 + gap)).floor() as usize).max(1);
    let width = ((room + gap) / columns as f32 - gap)
        .floor()
        .clamp(1.0, 240.0);
    for row in cards.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in row {
                ui.push_id(&c.uri, |ui| browse_tile(app, ui, c, width));
            }
        });
    }
}

fn browse_tile(app: &mut App, ui: &mut egui::Ui, c: &Card, width: f32) {
    let color = c
        .tile_color
        .as_deref()
        .and_then(|h| egui::Color32::from_hex(h).ok())
        .unwrap_or(app.palette.surface_active);
    let response = ui.add_sized(
        egui::vec2(width, 94.),
        egui::Button::new(
            egui::RichText::new(&c.title)
                .strong()
                .color(egui::Color32::WHITE),
        )
        .fill(color.gamma_multiply(0.72)),
    );
    if response.clicked()
        && let Some(a) = card_action(&c.uri)
    {
        app.actions.push(a);
    }
    if c.image.is_some() && ui.is_rect_visible(response.rect) {
        let size = egui::Vec2::splat(24.);
        let art = egui::Rect::from_min_size(response.rect.max - size - egui::Vec2::splat(4.), size);
        widgets::paint_cover(
            ui,
            &app.palette,
            c.image.as_deref(),
            art,
            3.,
            theme::Icon::Music,
            Some(app.backend.art()),
        );
    }
}
fn entity_row(app: &mut App, ui: &mut egui::Ui, c: &Card) {
    ui.horizontal(|ui| {
        let (cover, _) = ui.allocate_exact_size(egui::Vec2::splat(36.), egui::Sense::hover());
        widgets::paint_cover(
            ui,
            &app.palette,
            c.image.as_deref(),
            cover,
            4.,
            theme::Icon::Music,
            Some(app.backend.art()),
        );
        ui.vertical(|ui| {
            let row = ui.link(&c.title);
            if row.clicked()
                && let Some(action) = card_action(&c.uri)
            {
                app.actions.push(action);
            }
            card_menu(app, ui, c, &row);
            if !c.subtitle.is_empty() {
                ui.small(&c.subtitle);
            }
        });
    });
}
fn show_card(app: &mut App, ui: &mut egui::Ui, c: &Card) {
    let playable = matches!(
        c.kind.as_str(),
        "Track" | "Album" | "Artist" | "Playlist" | "Podcast"
    );
    let current = if c.kind == "Track" {
        app.now_playing().is_some_and(|now| now.uri == c.uri)
    } else {
        playable && app.playing_context_uri().as_deref() == Some(c.uri.as_str())
    };
    let cover = widgets::CardCover {
        circular: matches!(c.kind.as_str(), "Artist" | "User" | "AuthorV2"),
        playable,
        playing: current && app.believed_playing(),
    };
    let r = widgets::card(ui, app, c.image.as_deref(), &c.title, &c.subtitle, cover);
    if r.play {
        if current {
            app.actions.push(Action::TogglePlay);
        } else if c.kind == "Track" {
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
        && let Some(a) = card_action(&c.uri)
    {
        app.actions.push(a)
    }
    card_menu(app, ui, c, &r.response);
}
fn card_menu(app: &mut App, ui: &mut egui::Ui, c: &Card, response: &egui::Response) {
    fastframe_ui::Menu::new()
        .id(ui.make_persistent_id(("discovery-card", &c.uri)))
        .show_context(response, |ui| {
            if let Some(item) = c.item.as_deref() {
                widgets::item_menu(ui, app, item, None, None)
            } else if matches!(c.kind.as_str(), "Album" | "Playlist" | "Artist" | "Podcast") {
                widgets::context_menu_items(ui, app, &c.uri, &c.title, None)
            } else if widgets::menu_item(ui, &app.palette, None, &gettext(app.locale, "Copy link"))
            {
                app.actions.push(Action::CopyLink(c.uri.clone()));
            }
        });
}
fn heading(app: &mut App, ui: &mut egui::Ui, title: &str, link: Option<&View>) {
    let Some(target) = link else {
        if !title.is_empty() {
            theme::section_title(ui, &app.palette, title);
        }
        return;
    };
    let label = if *target == View::RecentSearches {
        gettext(app.locale, "Recent searches")
    } else {
        gettext(app.locale, "Show all")
    };
    // Lay out the action first so even a long shelf title cannot push it offscreen.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::link(ui, label, theme::medium(13.0), app.palette.secondary).clicked() {
                app.actions.push(open(target.clone()));
            }
            if !title.is_empty() {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    theme::section_title(ui, &app.palette, title);
                });
            }
        });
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
        if app.discovery.visible(&view).is_none() {
            return;
        }
    }
    if let View::Feed(active) = &view {
        use crate::discovery::FeedFilter::*;
        theme::section_title(ui, &palette, &gettext(locale, "What’s New"));
        let all = crate::i18n::pgettext(locale, "filter", "All");
        let music = gettext(locale, "Music");
        let spoken = gettext(locale, "Podcast & Shows");
        if let Some(f) = widgets::chips(
            ui,
            &palette,
            &[
                (All, all.as_ref()),
                (Music, music.as_ref()),
                (Episodes, spoken.as_ref()),
            ],
            *active,
        ) {
            app.actions.push(open(View::Feed(f)));
        }
    }
    if matches!(view, View::Timeline) {
        theme::section_title(ui, &palette, &gettext(locale, "Listening history"));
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
    } else if view == View::RecentSearches {
        theme::section_title(ui, &palette, &gettext(locale, "Recent searches"));
        if !app.settings.search_history.is_empty() {
            super::search::recent_terms(app, ui);
        }
    }
    let mut recent = (view == View::Browse).then_some(View::RecentSearches);
    if view == View::Browse && app.discovery.visible(&view).is_none() {
        heading(app, ui, "", recent.take().as_ref());
    }
    if app.discovery.view.as_ref() != Some(&view) {
        if app.network_reachable {
            app.actions.push(Action::ReadDiscovery(view.clone(), 0));
        }
        if app.discovery.visible(&view).is_none() {
            widgets::loading_row(ui, &palette, locale);
            return;
        }
    }
    if app.discovery.view.as_ref() == Some(&view)
        && let Some(error) = app.discovery.error.clone()
    {
        widgets::error_row(ui, app, &error, None);
        if ui.button(gettext(locale, "Retry").as_ref()).clicked() {
            let off = app.discovery.retry_offset;
            app.actions.push(Action::ReadDiscovery(view.clone(), off));
        }
    }
    if let Some(sheet) = app.discovery.visible(&view).cloned() {
        if !sheet.title.is_empty() || sheet.sections.iter().all(|s| s.cards.is_empty()) {
            heading(app, ui, &sheet.title, recent.take().as_ref());
        }
        if let View::Home(facet) = &view {
            let all = crate::i18n::pgettext(locale, "filter", "All");
            let mut options = vec![("", all.as_ref())];
            options.extend(
                sheet
                    .facets
                    .iter()
                    .map(|(id, label)| (id.as_str(), label.as_str())),
            );
            if let Some(f) = widgets::chips(ui, &palette, &options, facet.as_str()) {
                app.actions.push(open(View::Home(f.into())));
            }
        }
        for (index, section) in sheet.sections.iter().enumerate() {
            if section.cards.is_empty() {
                continue;
            }
            let title = if let Some(View::Search(_, kind)) = &section.more {
                kind.label(locale).into_owned()
            } else if view == View::Timeline {
                crate::util::format_date(locale, &section.title)
            } else {
                section.title.clone()
            };
            if matches!(view, View::Home(_))
                && title.is_empty()
                && super::home::web_quick_access(app, ui, &section.cards)
            {
                continue;
            }
            heading(
                app,
                ui,
                &title,
                recent.take().as_ref().or(section.more.as_ref()),
            );
            let playable_search =
                matches!(view, View::Search(..)) && section.cards.iter().any(|c| c.item.is_some());
            if !playable_search
                && matches!(
                    view,
                    View::Home(_) | View::Genre(_) | View::Search(_, Kind::All)
                )
                && !title.is_empty()
            {
                let key = format!("discovery-shelf-{index}");
                widgets::shelf_cards(ui, &palette, locale, &key, |ui| {
                    for c in &section.cards {
                        ui.push_id(&c.uri, |ui| show_card(app, ui, c));
                    }
                });
                continue;
            }
            if matches!(view, View::Timeline) {
                for (index, children) in crate::discovery::history_groups(&section.cards) {
                    let parent = &section.cards[index];
                    ui.push_id((&section.title, index), |ui| {
                        if children.is_empty() {
                            entity_row(app, ui, parent);
                        } else {
                            let fallback = gettext(locale, "Listening history");
                            let title = if parent.title.is_empty() {
                                fallback.as_ref()
                            } else {
                                parent.title.as_str()
                            };
                            egui::CollapsingHeader::new(format!("{title} ({})", children.len()))
                                .id_salt("session")
                                .show(ui, |ui| {
                                    if !parent.title.is_empty() {
                                        entity_row(app, ui, parent);
                                    }
                                    for child in children {
                                        ui.push_id(child, |ui| {
                                            entity_row(app, ui, &section.cards[child])
                                        });
                                    }
                                });
                        }
                    });
                }
                continue;
            }
            if playable_search || matches!(view, View::Search(_, Kind::All | Kind::Songs)) {
                for (i, c) in section.cards.iter().enumerate() {
                    ui.push_id((index, i), |ui| match c.item.as_deref() {
                        Some(item @ crate::api::models::PlayableItem::Track(_)) => {
                            super::search::song_row(
                                app,
                                ui,
                                item,
                                i,
                                matches!(view, View::Search(_, Kind::Songs)),
                            )
                        }
                        Some(crate::api::models::PlayableItem::Episode(episode)) => {
                            super::show::episode_row(app, ui, episode, c.image.as_deref())
                        }
                        _ => entity_row(app, ui, c),
                    });
                }
                continue;
            }
            if view == View::Browse {
                browse_tiles(app, ui, &section.cards);
                continue;
            }
            widgets::grid(ui, |ui| {
                for c in &section.cards {
                    ui.push_id(&c.uri, |ui| show_card(app, ui, c));
                }
            });
        }
        if sheet.sections.iter().all(|s| s.cards.is_empty()) {
            theme::section_title(
                ui,
                &palette,
                &if matches!(view, View::Feed(_)) {
                    gettext(locale, "No new releases from the creators you follow.")
                } else {
                    gettext(locale, "No results")
                },
            );
        }
        if let Some(offset) = sheet.next
            && app.network_reachable
            && app.discovery.pending.is_none()
            && app.discovery.error.is_none()
        {
            let control = ui.button(gettext(locale, "Load more").as_ref());
            if control.clicked() || ui.clip_rect().expand(120.).intersects(control.rect) {
                app.actions.push(Action::ReadDiscovery(view, offset))
            }
        }
    }
    if app
        .discovery
        .pending
        .is_some_and(|offset| offset > 0 || app.discovery.sheet.is_none())
    {
        widgets::loading_row(ui, &palette, locale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_open_native_profiles_but_authors_keep_their_own_page() {
        assert!(
            matches!(card_action("spotify:user:listener"), Some(Action::Open(Page::Profile(user, crate::free_profiles::Tab::Overview))) if user == "listener")
        );
        assert!(card_action("spotify:user:..").is_none());
        assert!(
            matches!(card_action("spotify:author:writer"), Some(Action::OpenUrl(url)) if url == "https://open.spotify.com/author/writer")
        );
    }

    #[test]
    fn live_events_opens_the_native_city_picker() {
        assert!(
            matches!(card_action("spotify:concerts"), Some(Action::Open(Page::Details(Details::Events(Events::Cities(query))))) if query.is_empty())
        );
        assert!(card_action("spotify:concerts:unknown").is_none());
    }

    #[test]
    fn audiobook_cards_open_the_native_show_page_without_playing() {
        assert!(
            matches!(card_action("spotify:show:book"), Some(Action::Open(Page::Show(id))) if id == "book")
        );
        assert!(card_action("spotify:show:book:chapter").is_none());
    }
}
