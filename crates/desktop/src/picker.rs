//! A retained Kit select with a fixed set of localized, typed choices.
use crate::locale::Locale;
use gpui_kit::{
    App, AppContext, Context, Div, Entity, IntoElement, ParentElement, SharedString, Styled,
    Subscription, Window,
    component::{
        ActiveTheme, IndexPath, Sizable,
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div, rems,
};

#[derive(Clone)]
struct Choice {
    ix: usize,
    label: &'static str,
}

impl SearchableListItem for Choice {
    type Value = usize;
    fn title(&self) -> SharedString {
        self.label.into()
    }
    fn value(&self) -> &usize {
        &self.ix
    }
}

type Options<T> = &'static [(T, &'static str, &'static str)];

pub(crate) struct Picker<T: 'static> {
    options: Options<T>,
    locale: Locale,
    state: Entity<SelectState<Vec<Choice>>>,
    _subscription: Subscription,
}

impl<T: PartialEq + Clone + 'static> Picker<T> {
    fn items(options: Options<T>, l: Locale) -> Vec<Choice> {
        options
            .iter()
            .enumerate()
            .map(|(ix, (_, zh, en))| Choice {
                ix,
                label: l.tr(zh, en),
            })
            .collect()
    }

    pub(crate) fn new<V: 'static>(
        options: Options<T>,
        value: &T,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<V>,
        change: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let selected = options
            .iter()
            .position(|item| &item.0 == value)
            .map(|ix| IndexPath::default().row(ix));
        let state =
            cx.new(|cx| SelectState::new(Self::items(options, locale), selected, window, cx));
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |view, _, event: &SelectEvent<Vec<Choice>>, w, cx| {
                if let SelectEvent::Confirm(Some(ix)) = event {
                    change(view, options[*ix].0.clone(), w, cx);
                    cx.notify();
                }
            },
        );
        Self {
            options,
            locale,
            state,
            _subscription: subscription,
        }
    }

    /// Update the committed value without firing a user selection event.
    pub(crate) fn sync(&mut self, value: &T, locale: Locale, w: &mut Window, cx: &mut App) {
        let selected = self.options.iter().position(|item| &item.0 == value);
        if self.locale == locale && self.state.read(cx).selected_value().copied() == selected {
            return;
        }
        self.state.update(cx, |state, cx| {
            if self.locale != locale {
                state.set_items(Self::items(self.options, locale), w, cx);
                self.locale = locale;
            }
            state.set_selected_index(selected.map(|ix| IndexPath::default().row(ix)), w, cx);
        });
    }

    pub(crate) fn select(
        &self,
        id: &'static str,
        label: &'static str,
        disabled: bool,
        cx: &App,
    ) -> impl IntoElement + Sizable + Styled + use<T> {
        Select::new(&self.state)
            .id(id)
            .accessibility_label(label)
            .bg(cx.theme().group_box)
            .disabled(disabled)
    }

    pub(crate) fn control(
        &self,
        id: &'static str,
        label: &'static str,
        disabled: bool,
        cx: &App,
    ) -> Div {
        div()
            .w(rems(14.))
            .max_w_full()
            .h_8()
            .flex_shrink_0()
            .child(self.select(id, label, disabled, cx))
    }
}
