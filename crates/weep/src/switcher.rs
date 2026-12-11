//! Ctrl+Tab's "Switch Files": Fleet's `switch-to-next-file` and
//! `switch-to-previous-file` (the owner's screencast of Fleet 1.48,
//! 2026-12-10). The open files in the order they were last shown, the
//! current one first; Ctrl+Tab opens it on the next file and moves on with
//! each Tab while Ctrl is held, and letting go of Ctrl opens the selected
//! file. The list is `list_popup`'s in its switcher form; these are its plain
//! rules, tested.

use gpui::Modifiers;

/// `key` first in the order of use, once.
pub fn touch<K: PartialEq + Copy>(order: &mut Vec<K>, key: K) {
    if order.first() == Some(&key) {
        return;
    }
    order.retain(|k| *k != key);
    order.insert(0, key);
}

/// The files of `tabs` in the order they were last shown: those in
/// `used`, most recent first, then the rest in their tabs' order (Fleet's
/// first list, with no file switched to yet, was the tab row's). A key
/// shown in two tabs comes once, at its first tab. Returns indexes into
/// `tabs`.
pub fn order<K: PartialEq + Copy>(tabs: &[K], used: &[K]) -> Vec<usize> {
    let mut seen: Vec<K> = Vec::new();
    let mut unique: Vec<usize> = Vec::new();
    for (ix, key) in tabs.iter().enumerate() {
        if !seen.contains(key) {
            seen.push(*key);
            unique.push(ix);
        }
    }
    let rank = |ix: &usize| {
        used.iter()
            .position(|k| *k == tabs[*ix])
            .unwrap_or(usize::MAX)
    };
    // A stable sort keeps the tab order among the files never shown.
    unique.sort_by_key(rank);
    unique
}

/// Where the selection starts: Ctrl+Tab on the file before the current one
/// in the order of use (the second row), Ctrl+Shift+Tab on the last row
/// (estimate: not seen in Fleet); the only file with one.
pub fn first_selection(len: usize, forward: bool) -> usize {
    match len {
        0 | 1 => 0,
        _ if forward => 1,
        _ => len - 1,
    }
}

/// The keys held with Tab when the list opened that its release waits
/// for: Ctrl, Alt or the platform key (Shift only turns the direction).
/// None held (the action run from Goto's Actions) and the list stays until
/// Enter, a click or Escape.
pub fn held(m: &Modifiers) -> bool {
    m.control || m.alt || m.platform
}

/// Whether letting go of keys ends the list: all of the held ones are up.
pub fn released(now: &Modifiers) -> bool {
    !held(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_of_use_puts_the_last_shown_first() {
        let mut used = Vec::new();
        touch(&mut used, 1);
        touch(&mut used, 2);
        touch(&mut used, 3);
        touch(&mut used, 2);
        assert_eq!(used, vec![2, 3, 1]);
        touch(&mut used, 2);
        assert_eq!(used, vec![2, 3, 1]);
    }

    /// The screencast: three tabs, Untitled1 shown; the list is the tab
    /// row's order; after switching to Untitled2 it is 2, 1, 3; after
    /// Untitled3, 3, 2, 1.
    #[test]
    fn files_never_shown_follow_in_tab_order() {
        let tabs = [1, 2, 3];
        assert_eq!(order(&tabs, &[1]), vec![0, 1, 2]);
        assert_eq!(order(&tabs, &[2, 1]), vec![1, 0, 2]);
        assert_eq!(order(&tabs, &[3, 2, 1]), vec![2, 1, 0]);
        assert_eq!(order(&tabs, &[]), vec![0, 1, 2]);
        // A closed file's place is skipped.
        assert_eq!(order(&tabs, &[9, 3]), vec![2, 0, 1]);
    }

    #[test]
    fn a_file_in_two_tabs_comes_once() {
        let tabs = [1, 2, 1, 3];
        assert_eq!(order(&tabs, &[3, 1]), vec![3, 0, 1]);
    }

    #[test]
    fn the_selection_starts_on_the_next_file() {
        assert_eq!(first_selection(3, true), 1);
        assert_eq!(first_selection(3, false), 2);
        assert_eq!(first_selection(1, true), 0);
        assert_eq!(first_selection(0, false), 0);
    }

    #[test]
    fn letting_go_of_ctrl_ends_it_but_not_of_shift() {
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        let ctrl_shift = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert!(held(&ctrl));
        assert!(held(&ctrl_shift));
        assert!(!released(&ctrl_shift));
        assert!(released(&shift));
        assert!(released(&Modifiers::default()));
    }
}
