//! Navigation and loading state for pages served by Spotify's Free web player.
use crate::i18n::{Locale, gettext};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    All,
    Songs,
    Artists,
    Albums,
    Playlists,
    People,
    Genres,
    Spoken,
    Shows,
    Episodes,
    Books,
    Authors,
}
impl Kind {
    pub fn label(self, locale: Locale) -> std::borrow::Cow<'static, str> {
        match self {
            Self::All => crate::i18n::pgettext(locale, "filter", "All"),
            Self::Songs => gettext(locale, "Songs"),
            Self::Artists => gettext(locale, "Artists"),
            Self::Albums => gettext(locale, "Albums"),
            Self::Playlists => gettext(locale, "Playlists"),
            Self::People => gettext(locale, "Profiles"),
            Self::Genres => gettext(locale, "Genres & Moods"),
            Self::Spoken => gettext(locale, "Podcasts & Shows"),
            Self::Shows => gettext(locale, "Podcasts"),
            Self::Episodes => gettext(locale, "Episodes"),
            Self::Books => gettext(locale, "Audiobooks"),
            Self::Authors => gettext(locale, "Authors"),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum FeedFilter {
    All,
    Music,
    Episodes,
}
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum View {
    Feed(FeedFilter),
    Search(String, Kind),
    Browse,
    RecentSearches,
    Timeline,
    Genre(String),
    GenreSection(String),
    Home(String),
    HomeSection(String),
}
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryGroup {
    Parent(String),
    Child(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub uri: String,
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
    pub tile_color: Option<String>,
    pub history: Option<HistoryGroup>,
    pub kind: String,
    pub item: Option<Box<crate::api::models::PlayableItem>>,
}
/// Group the full day's rows after paging, so a continuation can extend a parent on the preceding page.
pub fn history_groups(cards: &[Card]) -> Vec<(usize, Vec<usize>)> {
    let mut parents = std::collections::HashMap::new();
    let mut rows: Vec<(usize, Vec<usize>)> = Vec::new();
    for (index, card) in cards.iter().enumerate() {
        match &card.history {
            Some(HistoryGroup::Child(key)) if parents.contains_key(key.as_str()) => {
                let parent: usize = parents[key.as_str()];
                rows[parent].1.push(index);
                continue;
            }
            Some(HistoryGroup::Parent(key)) => {
                parents.entry(key.as_str()).or_insert(rows.len());
            }
            _ => {}
        }
        rows.push((index, Vec::new()));
    }
    rows
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub cards: Vec<Card>,
    pub more: Option<View>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub title: String,
    pub facets: Vec<(String, String)>,
    pub sections: Vec<Section>,
    pub chips: Vec<Kind>,
    pub next: Option<u32>,
}
#[derive(Default)]
pub struct State {
    pub view: Option<View>,
    pub sheet: Option<Arc<Sheet>>,
    pub pending: Option<u32>,
    pub error: Option<String>,
    pub retry_offset: u32,
    pub search_chips: Option<(String, Vec<Kind>)>,
    serial: u64,
    first: Option<Arc<Sheet>>,
    recent: std::collections::VecDeque<(View, Arc<Sheet>, Option<Arc<Sheet>>)>,
}
impl State {
    pub fn clear_account(&mut self) {
        let serial = self.serial.wrapping_add(1);
        *self = Self {
            serial,
            ..Default::default()
        };
    }
    pub fn leave(&mut self) {
        if let (Some(view), Some(sheet)) = (self.view.take(), self.sheet.take()) {
            self.recent.retain(|(old, _, _)| old != &view);
            self.recent.push_front((view, sheet, self.first.take()));
            self.recent.truncate(8);
        }
        self.pending = None;
        self.error = None;
        self.first = None;
    }
    pub fn visible(&self, view: &View) -> Option<&Arc<Sheet>> {
        if self.view.as_ref() == Some(view) {
            self.sheet.as_ref()
        } else {
            self.recent
                .iter()
                .find(|(v, _, _)| v == view)
                .map(|(_, s, _)| s)
        }
    }
    pub fn awaits(&self, view: &View, serial: u64, offset: u32) -> bool {
        self.view.as_ref() == Some(view) && self.serial == serial && self.pending == Some(offset)
    }
    pub fn begin(&mut self, view: &View, offset: u32) -> Option<u64> {
        if self.view.as_ref() != Some(view) {
            if offset != 0 {
                return None;
            }
            self.leave();
            if let Some((_, s, head)) = self
                .recent
                .iter()
                .position(|(v, _, _)| v == view)
                .and_then(|i| self.recent.remove(i))
            {
                self.sheet = Some(s);
                self.first = head;
            }
            self.view = Some(view.clone());
            self.error = None;
            self.pending = None;
        }
        if self.pending.is_some() || (offset != 0 && self.sheet.as_ref()?.next != Some(offset)) {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some(offset);
        self.retry_offset = offset;
        self.error = None;
        Some(self.serial)
    }
    pub fn finish(
        &mut self,
        view: &View,
        serial: u64,
        offset: u32,
        result: Result<Sheet, crate::api::ApiError>,
    ) {
        if !self.awaits(view, serial, offset) {
            return;
        }
        self.pending = None;
        match result {
            Err(e) => self.error = Some(e.to_string()),
            Ok(mut new) => {
                if let View::Search(term, Kind::All) = view {
                    self.search_chips = Some((term.clone(), new.chips.clone()))
                }
                if offset != 0
                    && let Some(old) = self.sheet.as_mut()
                {
                    let sheet = Arc::make_mut(old);
                    if matches!(view, View::Genre(_) | View::Browse) {
                        sheet.sections.extend(new.sections);
                        sheet.next = new.next.filter(|n| *n > offset);
                        return;
                    }
                    let mut seen: HashSet<_> = sheet
                        .sections
                        .iter()
                        .flat_map(|s| s.cards.iter().map(|c| c.uri.clone()))
                        .collect();
                    let mut added = false;
                    for mut s in new.sections.drain(..) {
                        if !matches!(view, View::Timeline) {
                            s.cards.retain(|c| seen.insert(c.uri.clone()));
                        }
                        added |= !s.cards.is_empty();
                        if let Some(prev) = sheet.sections.iter_mut().find(|x| x.title == s.title) {
                            prev.cards.extend(s.cards)
                        } else {
                            sheet.sections.push(s)
                        }
                    }
                    sheet.next = new.next.filter(|n| *n > offset && added);
                } else {
                    // A revalidation of the same first page must not discard the pages already scrolled through.
                    if self.first.as_deref() != Some(&new) {
                        let fresh = Arc::new(new);
                        self.first = Some(fresh.clone());
                        self.sheet = Some(fresh);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn discovery_back_revalidates_behind_cached_pages_and_account_reset_rejects_old_reads() {
        let v = View::Timeline;
        let mut s = State::default();
        let serial = s.begin(&v, 0).unwrap();
        let first = Sheet {
            next: Some(1),
            ..Default::default()
        };
        s.finish(&v, serial, 0, Ok(first.clone()));
        let serial = s.begin(&v, 1).unwrap();
        s.finish(&v, serial, 1, Ok(Sheet::default()));
        s.leave();
        assert!(s.visible(&v).unwrap().next.is_none());
        let serial = s.begin(&v, 0).unwrap();
        assert!(s.visible(&v).unwrap().next.is_none());
        s.finish(&v, serial, 0, Ok(first));
        assert!(s.visible(&v).unwrap().next.is_none());
        let stale = s.begin(&v, 0).unwrap();
        s.clear_account();
        assert!(s.visible(&v).is_none());
        let current = s.begin(&v, 0).unwrap();
        assert_ne!(stale, current);
        s.finish(&v, stale, 0, Ok(Sheet::default()));
        assert!(s.visible(&v).is_none());
    }
    #[test]
    fn discovery_navigation_cache_is_bounded() {
        let mut s = State::default();
        for i in 0..12 {
            let v = View::Genre(i.to_string());
            let serial = s.begin(&v, 0).unwrap();
            s.finish(&v, serial, 0, Ok(Sheet::default()));
            s.leave();
        }
        assert_eq!(s.recent.len(), 8);
        assert!(s.visible(&View::Genre("0".into())).is_none());
    }
}
