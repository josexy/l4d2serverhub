use super::*;
use crate::table::ServerRow;
use gpui_kit::Div;

pub(super) struct Grid {
    pub rows: Vec<Row>,
    pub chosen: HashSet<String>,
    pub pending: HashSet<String>,
    pub sort: Sort,
    pub locale: Locale,
    pub list: SavedList,
}

impl Grid {
    pub fn new(locale: Locale, list: SavedList) -> Self {
        Self {
            rows: vec![],
            chosen: HashSet::new(),
            pending: HashSet::new(),
            locale,
            list,
            sort: Sort::default(),
        }
    }
}

impl Saved {
    pub(super) fn empty(&self, cx: &App) -> Div {
        let l = self.session.read(cx).locale;
        let (icon, title, help) = if !self.query.is_empty() {
            (
                IconName::Search,
                l.tr(Msg::NoMatches),
                l.tr(Msg::TryAnotherSearch),
            )
        } else if self.list == SavedList::History {
            (
                IconName::RotateCcwClock,
                l.tr(Msg::NoHistory),
                l.tr(Msg::HistoryHelp),
            )
        } else if self.session.read(cx).library.favorites.is_empty() {
            (
                IconName::Star,
                l.tr(Msg::NoFavorites),
                l.tr(Msg::FavoritesHelp),
            )
        } else {
            (
                IconName::Star,
                l.tr(Msg::EmptyGroup),
                l.tr(Msg::EmptyGroupHelp),
            )
        };
        let t = cx.theme();
        h_flex()
            .size_full()
            .justify_center()
            .p_4()
            .gap_3p5()
            .child(ui::section_icon(icon, cx))
            .child(
                v_flex()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(rems(0.9375))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_sm().text_color(t.muted_foreground).child(help)),
            )
    }
}

impl ui::server_table::Rows for Grid {
    fn layout(&self) -> Layout {
        match self.list {
            SavedList::Favorites => Layout::Favorites,
            SavedList::History => Layout::History,
        }
    }
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn record(&self, ix: usize) -> ServerRow<'_> {
        (&self.rows[ix]).into()
    }
    fn locale(&self) -> Locale {
        self.locale
    }
    fn sort(&self) -> Sort {
        self.sort
    }
    fn checked(&self) -> Option<&HashSet<String>> {
        Some(&self.chosen)
    }
    fn refreshing(&self, address: &str) -> bool {
        self.pending.contains(address)
    }
}
