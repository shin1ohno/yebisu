//! Settings › Input, After copying: whether a selection that Copy: On
//! selection copied stays or goes (parity #943). It is a key of its own, not
//! a third value of `copy_on_select`, so an older build still reads the file.
use super::input_options::Field;

/// The stored choice: `keep` is the default and is not written.
pub(crate) const AFTER_COPY: Field = Field {
    key: "after_copy",
    off: "keep",
    on: "clear",
    default: false,
    get: |values| values.clear_after_copy,
    set: |values, clear| values.clear_after_copy = clear,
};
