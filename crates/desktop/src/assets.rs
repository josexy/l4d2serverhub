use gpui_kit::{
    AssetSource, SharedString,
    assets::{Assets, icon_assets},
};
use std::borrow::Cow;

icon_assets!(
    ExtraIcons,
    [
        Server,
        RotateCcwClock,
        Monitor,
        ShieldCheck,
        CircleMinus,
        CirclePause,
        CircleQuestionMark,
        ArrowUpDown,
        Bookmark,
        FolderPlus,
        SquarePen,
        Save,
        Download,
        Upload,
        Trash,
        Funnel,
        X,
        ChevronsLeft,
        ChevronsRight,
        Users,
    ]
);

pub(crate) struct HubAssets;
pub(crate) const LOGO: &str = "brand/128x128.png";
pub(crate) const TITLE_ICON: &str = "brand/32x32.png";

impl AssetSource for HubAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let image: &'static [u8] = match path {
            LOGO => include_bytes!("../../../assets/icons/128x128.png"),
            TITLE_ICON => include_bytes!("../../../assets/icons/32x32.png"),
            _ => {
                return match ExtraIcons.load(path)? {
                    Some(bytes) => Ok(Some(bytes)),
                    None => Assets.load(path),
                };
            }
        };
        Ok(Some(Cow::Borrowed(image)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut assets = Assets.list(path)?;
        assets.extend(ExtraIcons.list(path)?);
        assets.extend(
            [LOGO, TITLE_ICON]
                .into_iter()
                .filter(|name| name.starts_with(path))
                .map(SharedString::from),
        );
        Ok(assets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName::*;

    #[test]
    fn bundled_brand_and_table_icons_load_without_external_files() {
        for name in [LOGO, TITLE_ICON] {
            assert!(
                HubAssets
                    .load(name)
                    .unwrap()
                    .unwrap()
                    .starts_with(b"\x89PNG")
            );
        }
        let paths = HubAssets.list("icons/").unwrap();
        for icon in [
            Server,
            Star,
            StarFill,
            RotateCcwClock,
            Monitor,
            Settings,
            Info,
            Search,
            RefreshCw,
            ShieldCheck,
            CircleMinus,
            CirclePause,
            CircleQuestionMark,
            CircleCheck,
            CircleX,
            LoaderCircle,
            ArrowUpDown,
            SortAscending,
            SortDescending,
            ExternalLink,
        ] {
            let path = icon.path();
            assert!(paths.contains(&path), "{path}");
            assert!(
                !HubAssets.load(&path).unwrap().unwrap().is_empty(),
                "{path}"
            );
        }
    }
}
