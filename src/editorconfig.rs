use std::path::Path;

use ec4rs::property::TabWidth;

pub(crate) fn tab_width(path: &Path) -> Option<usize> {
    let mut properties = ec4rs::properties_of(path).ok()?;
    properties.use_fallbacks();

    match properties.get::<TabWidth>() {
        Ok(TabWidth::Value(width)) if width > 0 => Some(width),
        _ => None,
    }
}
