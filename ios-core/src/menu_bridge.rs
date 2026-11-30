//! C ABI for menus driven by a controller (`playwake_core::menu`): the keys a
//! pad's state gives and where the selection goes. The frontend draws the
//! focus and runs what the keys select.

use crate::input_route::PwPad;
use playwake_core::menu::{Focus, Group, Key, PadKeys};
use playwake_core::route::Routed;
use playwake_core::stream_menu::{self, Item, Offers};
use std::ffi::{CString, c_char};

/// What the client and the stream offer in the stream menu (`stream_menu::Offers`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PwMenuOffers {
    pub pc: bool,
    pub statistics: bool,
    pub mouse: bool,
    pub touch: bool,
    pub controls: bool,
}

/// Writes the stream menu's item codes, in order, into `out` (at most
/// `capacity`) and returns how many.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_stream_menu(offers: PwMenuOffers, out: *mut u32, capacity: usize) -> usize {
    let offers = Offers { pc: offers.pc, statistics: offers.statistics, mouse: offers.mouse, touch: offers.touch,
        controls: offers.controls };
    let items = stream_menu::items(offers);
    if out.is_null() { return 0; }
    let count = items.len().min(capacity);
    for (index, item) in items.into_iter().take(count).enumerate() {
        unsafe { *out.add(index) = item as u32 };
    }
    count
}

/// An item's English title; free with `pw_free_string`. Null for an unknown code.
#[unsafe(no_mangle)]
pub extern "C" fn pw_stream_menu_title(item: u32, pc: bool) -> *mut c_char {
    Item::from_code(item).map_or(std::ptr::null_mut(),
        |item| CString::new(stream_menu::title(item, pc, false)).unwrap_or_default().into_raw())
}

/// Where the selection is: item `index` of group `group`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PwFocus {
    pub group: u32,
    pub index: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn pw_menu_pad_new() -> *mut PadKeys {
    Box::into_raw(Box::default())
}

/// # Safety
/// `keys` must come from `pw_menu_pad_new`, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_menu_pad_free(keys: *mut PadKeys) {
    if !keys.is_null() { drop(unsafe { Box::from_raw(keys) }); }
}

/// # Safety
/// `keys` must come from `pw_menu_pad_new`, or be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_menu_pad_reset(keys: *mut PadKeys) {
    if let Some(keys) = unsafe { keys.as_mut() } { keys.reset(); }
}

/// Writes the codes of the keys `pad` gives at `now_ms` into `out`, at most
/// `capacity`, and returns how many it wrote.
///
/// # Safety
/// `keys` must come from `pw_menu_pad_new`; `pad` must be valid; `out` must
/// hold `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_menu_pad_feed(keys: *mut PadKeys, pad: *const PwPad, now_ms: f64, out: *mut u8, capacity: usize) -> usize {
    let (Some(keys), Some(pad)) = (unsafe { keys.as_mut() }, unsafe { pad.as_ref() }) else { return 0 };
    let state = Routed { axes: pad.axes, buttons: pad.buttons, lt: pad.lt, rt: pad.rt };
    let codes: Vec<u8> = keys.feed(&state, now_ms).into_iter().map(|key| key as u8).take(capacity).collect();
    if !codes.is_empty() && !out.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(codes.as_ptr(), out, codes.len()) };
    }
    codes.len()
}

/// Moves `focus` for the key `code` over `groups` groups shown top to
/// bottom, `counts[i]` items in rows of `columns[i]` each; a group with
/// `row_starts[i]` is entered at the start of a row (`menu::Group`).
///
/// # Safety
/// `counts` and `columns` must hold `groups` values, `row_starts` too or be
/// null (no such group); `focus` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pw_menu_step(counts: *const u32, columns: *const u32, row_starts: *const bool, groups: usize,
    focus: *mut PwFocus, code: u8)
{
    let (Some(focus), Some(key)) = (unsafe { focus.as_mut() }, Key::from_code(code)) else { return };
    let layout: Vec<Group> = if groups == 0 || counts.is_null() || columns.is_null() {
        Vec::new()
    } else {
        let (counts, columns) = unsafe { (std::slice::from_raw_parts(counts, groups), std::slice::from_raw_parts(columns, groups)) };
        let row_starts = if row_starts.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(row_starts, groups) } };
        counts.iter().zip(columns).enumerate().map(|(i, (&count, &columns))| Group { count: count as usize,
            columns: columns as usize, row_start: row_starts.get(i).copied().unwrap_or(false) }).collect()
    };
    let moved = playwake_core::menu::step(&layout, Focus { group: focus.group as usize, index: focus.index as usize }, key);
    *focus = PwFocus { group: moved.group as u32, index: moved.index as u32 };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(keys: *mut PadKeys, buttons: u16, now_ms: f64) -> Vec<u8> {
        let pad = PwPad { axes: [0; 4], buttons, lt: 0, rt: 0 };
        let mut out = [0u8; 16];
        let count = unsafe { pw_menu_pad_feed(keys, &pad, now_ms, out.as_mut_ptr(), out.len()) };
        out[..count].to_vec()
    }

    #[test]
    fn a_pad_gives_key_codes_after_priming() {
        let keys = pw_menu_pad_new();
        assert!(feed(keys, 16, 0.0).is_empty());
        assert!(feed(keys, 0, 10.0).is_empty());
        assert_eq!(feed(keys, 16, 20.0), vec![Key::Accept as u8]);
        unsafe { pw_menu_pad_reset(keys) };
        assert!(feed(keys, 32, 30.0).is_empty());
        unsafe { pw_menu_pad_free(keys) };
    }

    #[test]
    fn feed_writes_no_more_than_capacity() {
        let keys = pw_menu_pad_new();
        feed(keys, 0, 0.0);
        let pad = PwPad { axes: [0; 4], buttons: 16 | 32 | 4096, lt: 0, rt: 0 };
        let mut out = [0u8; 2];
        assert_eq!(unsafe { pw_menu_pad_feed(keys, &pad, 10.0, out.as_mut_ptr(), 2) }, 2);
        assert_eq!(out, [Key::Accept as u8, Key::Back as u8]);
        unsafe { pw_menu_pad_free(keys) };
    }

    #[test]
    fn step_moves_over_the_groups() {
        let counts = [2u32, 6];
        let columns = [1u32, 3];
        let mut focus = PwFocus { group: 0, index: 1 };
        unsafe { pw_menu_step(counts.as_ptr(), columns.as_ptr(), std::ptr::null(), 2, &mut focus, Key::Down as u8) };
        assert_eq!(focus, PwFocus { group: 1, index: 0 });
        unsafe { pw_menu_step(counts.as_ptr(), columns.as_ptr(), std::ptr::null(), 2, &mut focus, Key::Down as u8) };
        assert_eq!(focus, PwFocus { group: 1, index: 3 });
        unsafe { pw_menu_step(counts.as_ptr(), columns.as_ptr(), std::ptr::null(), 2, &mut focus, 200) };
        assert_eq!(focus, PwFocus { group: 1, index: 3 }, "an unknown code leaves it");
    }

    #[test]
    fn up_onto_a_shelf_reaches_the_start_of_its_row() {
        // Resume and Quit above three games across; Up from the third.
        let (counts, columns, row_starts) = ([2u32, 6], [2u32, 3], [true, false]);
        let mut focus = PwFocus { group: 1, index: 2 };
        unsafe { pw_menu_step(counts.as_ptr(), columns.as_ptr(), row_starts.as_ptr(), 2, &mut focus, Key::Up as u8) };
        assert_eq!(focus, PwFocus { group: 0, index: 0 });
    }
}
