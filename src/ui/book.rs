use crate::{
    api::models::Show,
    app::App,
    i18n::gettext,
    model::{Action, Page, ShowPage},
    theme, util,
};
pub(super) fn details(app: &mut App, ui: &mut egui::Ui, show: &Show, page: &ShowPage) {
    let Some(book) = &show.book else { return };
    let locale = app.locale;
    for (label, names) in [
        (gettext(locale, "Authors"), &book.authors),
        (gettext(locale, "Narrators"), &book.narrators),
    ] {
        if !names.is_empty() {
            ui.label(format!("{label}: {}", names.join(", ")));
        }
    }
    if let Some(ms) = book.duration_ms {
        ui.weak(util::format_episode_ms(locale, ms));
    }
    if book.upsell {
        ui.strong(gettext(
            locale,
            "This audiobook is not included with your account.",
        ));
    }
    if !show.description.is_empty() {
        ui.add_space(12.0);
        ui.collapsing(gettext(locale, "About"), |ui| {
            ui.label(util::strip_html(&show.description));
        });
    }
    ui.add_space(12.0);
    theme::section_title(ui, &app.palette, &gettext(locale, "Chapters"));
    let list = &page.chapters;
    const ROW: f32 = 34.0;
    super::widgets::virtual_rows(ui, list.items.len(), ROW, |ui, i| {
        let ch = &list.items[i];
        // Reserve the trailing details before giving the title the remaining width.
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ROW),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.set_min_height(ROW);
                if let Some(ms) = ch.duration_ms {
                    theme::subtle(ui, &app.palette, &util::format_episode_ms(locale, ms));
                }
                if ch.payment_required {
                    theme::subtle(ui, &app.palette, &gettext(locale, "Locked"));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    theme::text(ui, &ch.name, theme::regular(14.0), app.palette.text);
                });
            },
        );
    });
    if list.loading {
        ui.spinner();
    } else if let Some(err) = &list.error {
        super::widgets::error_row(ui, app, err, Some(Page::Show(show.id.clone())));
    } else if list.items.is_empty() {
        ui.weak(gettext(locale, "No chapters listed."));
    }
    if list.next_offset.is_some()
        && !list.loading
        && ui.button(gettext(locale, "Load more chapters")).clicked()
    {
        app.actions
            .push(Action::LoadMore(Page::Show(show.id.clone())));
    }
    related(app, ui, page, true);
}
pub(super) fn related(app: &mut App, ui: &mut egui::Ui, page: &ShowPage, book: bool) {
    if let Some(rows) = page.related.get().filter(|rows| !rows.is_empty()) {
        ui.add_space(16.0);
        theme::section_title(
            ui,
            &app.palette,
            &if book {
                gettext(app.locale, "More audiobooks like this")
            } else {
                gettext(app.locale, "More podcasts like this")
            },
        );
        for (name, id) in rows {
            if ui.link(name).clicked() {
                app.actions.push(Action::Open(Page::Show(id.clone())));
            }
        }
    }
}
