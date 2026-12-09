//! Which log records the add-on prints.

/// Whether a record is the add-on's own.
///
/// The WebSocket library's trace lines carry whole frames, the token included, so
/// they never print, whatever level a logger sets.
pub fn allowed(meta: &log::Metadata) -> bool {
    let target = meta.target();
    target == "addon" || target.starts_with("addon::")
}
