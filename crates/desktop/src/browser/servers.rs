//! Public results keep the upstream page intact and sort a local index.
use crate::{
    locale::Locale,
    models::ServerSnapshot,
    table::{Field, ServerRow, Sort, primary_mode},
    ui::server_table::{Layout, Rows, Update},
};

pub(super) struct Servers {
    rows: Vec<ServerSnapshot>,
    order: Vec<usize>,
    sort: Sort,
    locale: Locale,
}

impl Servers {
    pub(super) fn new(locale: Locale) -> Self {
        Self {
            rows: vec![],
            order: vec![],
            sort: Sort::default(),
            locale,
        }
    }
    pub(super) fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
        if self.sort.field() == Some(Field::Tags) {
            self.order = self.sort.order(&self.rows, locale);
        }
    }
    pub(super) fn replace(&mut self, row: &ServerSnapshot) -> Update {
        let Some(old) = self.rows.iter_mut().find(|r| r.address == row.address) else {
            return Update::Unchanged;
        };
        let mode_changed = primary_mode(Some(old), &[]) != primary_mode(Some(row), &[]);
        let sort_changed = match self.sort.field() {
            Some(Field::Players) => old.players != row.players,
            Some(Field::Ping) => old.ping_ms != row.ping_ms,
            Some(Field::Name) => old.name != row.name,
            Some(Field::Map) => old.map != row.map,
            Some(Field::Tags) => mode_changed,
            _ => false,
        };
        let visible_change = mode_changed
            || old.name != row.name
            || old.map != row.map
            || old.players != row.players
            || old.max_players != row.max_players
            || old.ping_ms != row.ping_ms
            || old.vac_secured != row.vac_secured
            || old.last_query_error != row.last_query_error;
        // Keep detail-only fields current even when the table can reuse its paint.
        old.clone_from(row);
        if sort_changed {
            let order = self.sort.order(&self.rows, self.locale);
            if self.order != order {
                self.order = order;
                return Update::Reorder;
            }
        }
        if visible_change {
            Update::Repaint
        } else {
            Update::Unchanged
        }
    }
    pub(super) fn set_rows(&mut self, rows: Vec<ServerSnapshot>) {
        self.order = self.sort.order(&rows, self.locale);
        self.rows = rows;
    }
    pub(super) fn sort_by(&mut self, field: Field) {
        self.sort.toggle(field);
        self.order = self.sort.order(&self.rows, self.locale);
    }

    pub(super) fn row(&self, row_ix: usize) -> &ServerSnapshot {
        &self.rows[self.order[row_ix]]
    }
    pub(super) fn by_address(&self, address: &str) -> Option<&ServerSnapshot> {
        self.rows.iter().find(|row| row.address == address)
    }
}

impl Rows for Servers {
    fn layout(&self) -> Layout {
        Layout::Public
    }
    fn len(&self) -> usize {
        self.order.len()
    }
    fn record(&self, ix: usize) -> ServerRow<'_> {
        self.row(ix).into()
    }
    fn locale(&self) -> Locale {
        self.locale
    }
    fn sort(&self) -> Sort {
        self.sort
    }
}
