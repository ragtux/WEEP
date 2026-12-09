//! Vim mode's keys: Fleet's `vimEmulationEnabled` (its Settings row
//! "Enable Vim emulation", General) and WEEP's own `weep.vim.*`, which take
//! the mode past the editor (lists, single-line fields) and choose the Ctrl
//! chords it takes from the keymap.

use crate::Settings;

impl Settings {
    /// `vimEmulationEnabled`: "Enable Vim emulation" ("Experimental version
    /// with limited features"). Default false (Fleet's page, the vim probe).
    pub fn vim_emulation_enabled(&self) -> bool {
        self.bool("vimEmulationEnabled").unwrap_or(false)
    }

    /// `weep.vim.lists` (WEEP's own): with vim mode on, j and k, gg and G,
    /// Ctrl+D and Ctrl+U and `/` move in every list (Fleet's j and k open
    /// a tree's speed search instead). Default true.
    pub fn weep_vim_lists(&self) -> bool {
        self.vim_emulation_enabled() && self.bool("weep.vim.lists").unwrap_or(true)
    }

    /// `weep.vim.fields` (WEEP's own): with vim mode on, Escape in a
    /// single-line field (the find bar, Goto, the prompts) goes to normal
    /// mode, and a second Escape does what one did before. Default true.
    pub fn weep_vim_fields(&self) -> bool {
        self.vim_emulation_enabled() && self.bool("weep.vim.fields").unwrap_or(true)
    }

    /// `weep.vim.ctrlKeys` (WEEP's own): the Ctrl chords vim mode takes from
    /// the keymap, as a string of their keys ("dufbeyorawx[" takes Ctrl+D,
    /// Ctrl+U, ...); None for the default, the chords Fleet's plugin takes
    /// (`weep_vim::FLEET_CTRL_CHORDS`). Upper case reads as lower case.
    pub fn weep_vim_ctrl_keys(&self) -> Option<Vec<char>> {
        let keys = self.str("weep.vim.ctrlKeys")?;
        let mut out: Vec<char> = Vec::new();
        for c in keys.chars().filter(|c| !c.is_whitespace()) {
            let c = c.to_ascii_lowercase();
            if !out.contains(&c) {
                out.push(c);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::Settings;

    #[test]
    fn off_by_default_and_the_rest_follow_it() {
        let s = Settings::parse("{}").unwrap();
        assert!(!s.vim_emulation_enabled());
        assert!(!s.weep_vim_lists());
        assert!(!s.weep_vim_fields());
        assert_eq!(s.weep_vim_ctrl_keys(), None);
        let s = Settings::parse(r#"{"vimEmulationEnabled": true}"#).unwrap();
        assert!(s.vim_emulation_enabled());
        assert!(s.weep_vim_lists());
        assert!(s.weep_vim_fields());
        let s = Settings::parse(
            r#"{"vimEmulationEnabled": true, "weep.vim.lists": false, "weep.vim.ctrlKeys": "DUv v["}"#,
        )
        .unwrap();
        assert!(!s.weep_vim_lists());
        assert!(s.weep_vim_fields());
        assert_eq!(s.weep_vim_ctrl_keys(), Some(vec!['d', 'u', 'v', '[']));
    }
}
