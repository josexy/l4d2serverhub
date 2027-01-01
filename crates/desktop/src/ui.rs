//! Shared GPUI Kit components for the desktop app.
//!
//! Pages supply stable IDs, localized labels and listeners. Keep input state,
//! subscriptions and commands in the owning view so each page stays independent.
//! Reuse a Kit builder directly when it already expresses the whole control.

mod controls;
pub(crate) mod dialog;
pub(crate) mod form;
mod layout;
mod pagination;
mod picker;
pub(crate) mod server_table;

pub(crate) use controls::{ExternalLink, SearchInput, icon_button, toolbar_button};
pub(crate) use layout::{
    inline_error, inset, page, page_header, panel, property_row, section_header, section_icon,
};
pub(crate) use pagination::{PaginationBar, page_size_menu};
pub(crate) use picker::Picker;
pub(crate) use server_table::ServerTable;
