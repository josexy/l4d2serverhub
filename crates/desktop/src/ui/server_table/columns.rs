//! Only the edge controls, extra history column and column proportions vary by list.
use crate::{
    locale::{Locale, Msg},
    table::Field,
};
use gpui_kit::{
    Edges, Pixels,
    component::{Size, scroll::Scrollbar, table::Column},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    Public,
    Favorites,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Leading,
    Data(Field),
    Actions,
}

const SHARED_FIELDS: [Field; 6] = [
    Field::Name,
    Field::Address,
    Field::Map,
    Field::Players,
    Field::Ping,
    Field::Tags,
];

impl Layout {
    pub(super) fn count(self) -> usize {
        // The connection timestamp follows the six shared fields in history.
        SHARED_FIELDS.len() + 2 + usize::from(self == Self::History)
    }

    pub(super) fn slot(self, ix: usize) -> Slot {
        if ix == 0 {
            Slot::Leading
        } else if ix + 1 == self.count() {
            Slot::Actions
        } else if let Some(&field) = SHARED_FIELDS.get(ix - 1) {
            Slot::Data(field)
        } else {
            Slot::Data(Field::Connected)
        }
    }

    pub(super) fn caption(self, l: Locale) -> &'static str {
        l.tr(match self {
            Self::Public => Msg::PublicServers,
            Self::Favorites => Msg::Favorites,
            Self::History => Msg::History,
        })
    }

    pub(super) fn prefix(self) -> &'static str {
        if self == Self::Public { "" } else { "saved-" }
    }

    pub(super) fn label(self, slot: Slot, l: Locale) -> &'static str {
        l.tr(match slot {
            Slot::Leading => return "",
            Slot::Actions if self == Self::Public => Msg::Join,
            Slot::Actions => return "",
            Slot::Data(field) => match field {
                Field::Name => Msg::Server,
                Field::Address => Msg::Address,
                Field::Map => Msg::Map,
                Field::Players => Msg::Players,
                Field::Ping => Msg::Ping,
                Field::Tags => Msg::Tags,
                Field::Connected => Msg::Connected,
                Field::Count => Msg::JoinCount,
            },
        })
    }

    // Preserve existing column keys and control IDs across the three views.
    pub(super) fn key(self, slot: Slot) -> &'static str {
        match slot {
            Slot::Leading if self == Self::Public => "Star",
            Slot::Leading => "Select",
            Slot::Actions if self == Self::Public => "Join",
            Slot::Actions => "Actions",
            Slot::Data(field) => match field {
                Field::Name => "Name",
                Field::Address => "Address",
                Field::Map => "Map",
                Field::Players => "Players",
                Field::Ping => "Ping",
                Field::Tags if self == Self::Public => "Mode",
                Field::Tags => "Tags",
                Field::Connected => "Connected",
                Field::Count => "Count",
            },
        }
    }

    fn width(self, slot: Slot) -> f32 {
        // Preferred widths are in rems.
        let (public, saved) = match slot {
            Slot::Leading => (2.75, 2.25),
            Slot::Data(Field::Name) => (16.875, if self == Self::History { 13.75 } else { 11.25 }),
            Slot::Data(Field::Address) => (10.75, 9.875),
            Slot::Data(Field::Map) => (10., 7.5),
            Slot::Data(Field::Players) => (5.375, 4.75),
            Slot::Data(Field::Ping) => (5.625, 5.),
            Slot::Data(Field::Tags) => (7., 5.),
            Slot::Data(Field::Connected) => return 9.5,
            Slot::Data(Field::Count) => return 5.,
            // The join button and the three saved actions both take 5 rem.
            Slot::Actions => return 6.5,
        };
        if self == Self::Public { public } else { saved }
    }
}

impl Slot {
    pub(super) fn numeric(self) -> bool {
        matches!(
            self,
            Self::Data(Field::Players | Field::Ping | Field::Count)
        )
    }
}

pub(super) struct Columns {
    pub(super) layout: Layout,
    total: f32,
    unit: Pixels,
    manual: Vec<Pixels>,
}

impl Columns {
    pub(super) fn new(layout: Layout) -> Self {
        let total = (0..layout.count())
            .map(|ix| layout.width(layout.slot(ix)))
            .sum();
        Self {
            layout,
            total,
            unit: Pixels::default(),
            manual: Vec::new(),
        }
    }

    pub(super) fn fit(&mut self, width: Pixels, rem: Pixels) -> bool {
        let unit = (width / self.total).max(rem);
        if !self.manual.is_empty() || self.unit == unit {
            return false;
        }
        self.unit = unit;
        true
    }

    pub(super) fn keep_widths(&mut self, widths: &[Pixels]) {
        self.manual = widths.to_vec();
    }

    pub(super) fn fills(&self, ix: usize) -> bool {
        self.manual.is_empty() && self.layout.slot(ix) == Slot::Data(Field::Name)
    }

    pub(super) fn column(&self, ix: usize, locale: Locale, rem: Pixels) -> Column {
        let layout = self.layout;
        let slot = layout.slot(ix);
        let preferred = layout.width(slot);
        let width = self
            .manual
            .get(ix)
            .copied()
            .unwrap_or(self.unit.max(rem) * preferred);
        let minimum = if layout == Layout::Public { 0.75 } else { 0.85 };
        let key = format!("{}{}", layout.prefix(), layout.key(slot));
        let column = Column::new(key, layout.label(slot, locale))
            .width(width)
            .min_width(rem * (preferred * minimum))
            .movable(false)
            .resizable(matches!(slot, Slot::Data(_)));
        match slot {
            Slot::Leading => column.fixed_left().text_center(),
            // Kit overlays the scrollbar on the last column. Keep its full
            // hit area clear of the row buttons, even in narrow windows.
            Slot::Actions => column.fixed_right().text_center().paddings(Edges {
                right: Scrollbar::width(),
                ..Size::Medium.table_cell_padding()
            }),
            _ if slot.numeric() => column.text_right(),
            _ => column,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TextAlign, component::table::ColumnFixed, px};

    #[test]
    fn all_lists_share_order_alignment_and_keep_resized_widths() {
        let rem = px(16.);
        for layout in [Layout::Public, Layout::Favorites, Layout::History] {
            let mut columns = Columns::new(layout);
            assert_eq!(
                layout.count(),
                if layout == Layout::History { 9 } else { 8 }
            );
            let last = layout.count() - 1;
            let column = |ix| columns.column(ix, Locale::En, rem);
            assert_eq!(column(0).fixed, Some(ColumnFixed::Left));
            assert_eq!(column(last).fixed, Some(ColumnFixed::Right));
            assert!(!column(0).resizable && !column(last).resizable);
            for (ix, msg) in [
                Msg::Server,
                Msg::Address,
                Msg::Map,
                Msg::Players,
                Msg::Ping,
                Msg::Tags,
            ]
            .into_iter()
            .enumerate()
            {
                let col = column(ix + 1);
                assert_eq!(col.name.as_ref(), Locale::En.tr(msg));
                assert!(col.resizable && !col.movable);
                assert_eq!(
                    col.align == TextAlign::Right,
                    matches!(msg, Msg::Players | Msg::Ping)
                );
                assert_eq!(columns.fills(ix + 1), ix == 0);
            }
            if layout == Layout::History {
                assert_eq!(
                    column(last - 1).name.as_ref(),
                    Locale::En.tr(Msg::Connected)
                );
            }
            assert!(columns.fit(px(1600.), rem));
            assert!(!columns.fit(px(1600.), rem));
            let mut widths: Vec<_> = (0..layout.count())
                .map(|ix| columns.column(ix, Locale::En, rem).width)
                .collect();
            widths[1] = px(357.);
            columns.keep_widths(&widths);
            assert!(!columns.fit(px(900.), rem));
            assert!(!columns.fills(1));
            assert_eq!(columns.column(1, Locale::Zh, rem).width, widths[1]);
        }
    }
}
