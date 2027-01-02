//! The layout of our keyboard: a US one, plus a few hundred characters more that phones and other keyboards can type.
//!
//! What was learned the hard way, and is checked every time it is built:
//! * Chromium (and with it Electron apps) drops key codes it does not know, and turns some it knows into commands,
//!   whatever character lies on them. So the extra characters only go on codes it knows but does nothing with.
//! * Terminals act on real keys by their place: the extra characters never lie on a key that a browser can send.
//! * The window manager looks up shortcuts by the key's name in its own layout and by the exact modifiers (a character
//!   on the key that is Print there took a screenshot). So their first two levels stay free: the others need Mod5 or
//!   Mod3, which no shortcut uses.
//! * There are four groups at most. Each one is a whole US layout, like a real second one: apps look a key up in the
//!   current group, and one with only the extra keys in it left every ordinary key dead.
//! * Keys that Chromium drops but that hold a character (the "$" and "€" of some multimedia keyboards, brackets on the
//!   number pad) are emptied, so nobody finds "$" there first.

use crate::library;
use anyhow::{Result, anyhow, bail};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CString, c_char, c_int, c_void};

library! {
    pub(super) Xkb from ["libxkbcommon.so.0"] {
        fn xkb_context_new(flags: c_int) -> *mut c_void;
        fn xkb_context_unref(c: *mut c_void);
        fn xkb_keymap_new_from_string(c: *mut c_void, s: *const c_char, format: c_int, flags: c_int) -> *mut c_void;
        fn xkb_keymap_unref(k: *mut c_void);
        fn xkb_keymap_get_as_string(k: *mut c_void, format: c_int) -> *mut c_char;
        fn xkb_keymap_num_layouts(k: *mut c_void) -> u32;
        fn xkb_keymap_num_layouts_for_key(k: *mut c_void, key: u32) -> u32;
        fn xkb_keymap_num_levels_for_key(k: *mut c_void, key: u32, layout: u32) -> u32;
        fn xkb_keymap_key_get_name(k: *mut c_void, key: u32) -> *const c_char;
        fn xkb_keymap_key_get_syms_by_level(k: *mut c_void, key: u32, layout: u32, level: u32, out: *mut *const u32) -> c_int;
        fn xkb_keymap_key_get_mods_for_level(k: *mut c_void, key: u32, layout: u32, level: u32, out: *mut u32, size: usize) -> usize;
        fn xkb_state_new(k: *mut c_void) -> *mut c_void;
        fn xkb_state_unref(s: *mut c_void);
        fn xkb_state_update_key(s: *mut c_void, key: u32, direction: c_int) -> c_int;
        fn xkb_state_update_mask(s: *mut c_void, depressed: u32, latched: u32, locked: u32, dg: u32, lg: u32, kg: u32) -> c_int;
        fn xkb_state_serialize_mods(s: *mut c_void, what: c_int) -> u32;
        fn xkb_state_serialize_layout(s: *mut c_void, what: c_int) -> u32;
        fn xkb_state_key_get_utf8(s: *mut c_void, key: u32, out: *mut c_char, size: usize) -> c_int;
        fn xkb_keysym_to_utf32(sym: u32) -> u32;
        fn xkb_utf32_to_keysym(c: u32) -> u32;
        fn xkb_keysym_get_name(sym: u32, out: *mut c_char, size: usize) -> c_int;
    }
}

/// Key codes (as in Wayland keymaps: the kernel's plus 8) Chromium takes from a keyboard, from its table
/// ui/events/keycodes/dom/dom_code_data.inc, up to 255.
const CHROMIUM: &[std::ops::RangeInclusive<u8>] = &[
    9..=91, 93..=102, 104..=108, 110..=119, 121..=137, 139..=146, 148..=148, 150..=152, 158..=158, 160..=160, 163..=164, 166..=167, 169..=169,
    171..=177, 179..=182, 187..=202, 209..=209, 212..=212, 214..=218, 225..=225, 232..=233, 235..=243, 252..=252,
];
/// Those of them it gives no meaning of its own (not in kDomCodeToKeyboardCodeMap of dom_us_layout_data.h) and no browser
/// sends: here the extra characters go.
const INERT: [u8; 22] = [126, 128, 158, 160, 169, 175, 176, 177, 182, 190, 209, 215, 216, 217, 218, 235, 239, 240, 241, 242, 243, 252];
/// Helpers behind modifiers, never touched; and the number pad's brackets, which are emptied.
const KEEP: [&str; 7] = ["LVL3", "LVL5", "ALT", "META", "SUPR", "HYPR", "MDSW"];
const BRACKETS: [&str; 2] = ["I187", "I188"];
const GROUPS: usize = 4;
/// The keys every US keyboard has (no number pad): what lies on them is typed there.
const BLOCK: std::ops::RangeInclusive<u32> = 10..=65;

/// The characters, the most important first: they get the plainest places.
fn characters() -> Vec<char> {
    let span = |a: u32, b: u32, skip: &str| (a..=b).filter_map(char::from_u32).filter(|c| !skip.contains(*c)).collect::<String>();
    let all = [
        // what the iPhone's keyboards have (English with all long presses, Russian)
        "€£¥•¢₩₽₹…–—°§¿¡«»‰‹›≠≈±".into(),
        "éÉèÈêÊëËáÁàÀâÂäÄãÃåÅæÆçÇíÍìÌîÎïÏñÑóÓòÒôÔöÖõÕøØœŒßúÚùÙûÛüÜÿŸāĀćĆčČēĒėĖęĘīĪįĮłŁńŃōŌśŚšŠūŪźŹżŻžŽ".into(),
        span(0x410, 0x44f, ""), "Ёё№".into(),
        // often needed elsewhere
        "©®™×÷·¶†‡≤≥∞√−πµ½¼¾¹²³ªº".into(), "ЄєІіЇїҐґЎў".into(), "₺₪₫₦₱₴₸₿₡₲₵₭₮₼₾₣₤₧฿¤".into(), "←↑→↓✓✗".into(),
        span(0xa0, 0xff, "\u{ad}"),
        // as far as there is room
        "‼⁄‒―∑∆∂∫∈∅∩∪≡∀∃Ω℃℉⅓⅔⅛⅜⅝⅞⁰⁴⁵⁶⁷⁸⁹".into(), span(0x100, 0x17f, "ĲĳĸĿŀŉſ"), "↔↕⇐⇒⇔★☆◦‣●○■□♪♫♠♣♥♦".into(),
    ].concat();
    let mut seen = HashSet::new();
    all.chars().filter(|c| seen.insert(*c)).collect()
}
/// How many of them must find a place.
const MUST: usize = 190;

/// How a character is typed: a key (the kernel's code), the modifiers and the group it needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub key: u32,
    pub mods: u32,
    pub group: u32,
}

pub struct Keymap {
    x: &'static Xkb,
    map: *mut c_void,
    context: *mut c_void,
}

// (libxkbcommon keeps nothing of a thread in them, and they are never used by two at once: see Hands)
unsafe impl Send for Keymap {}

impl Drop for Keymap {
    fn drop(&mut self) {
        unsafe {
            (self.x.xkb_keymap_unref)(self.map);
            (self.x.xkb_context_unref)(self.context);
        }
    }
}

const START: &str = "xkb_keymap { xkb_keycodes { include \"evdev+aliases(qwerty)\" }; xkb_types { include \"complete\" }; xkb_compat { include \"complete\" }; xkb_symbols { include \"pc+us";

impl Keymap {
    fn compile(text: &str) -> Result<Keymap> {
        let x = Xkb::get()?;
        let c = CString::new(text)?;
        unsafe {
            let context = (x.xkb_context_new)(0);
            if context.is_null() {
                bail!("libxkbcommon does not start");
            }
            let map = (x.xkb_keymap_new_from_string)(context, c.as_ptr(), 1, 0);
            if map.is_null() {
                (x.xkb_context_unref)(context);
                bail!("the keyboard layout can't be built");
            }
            Ok(Keymap { x, map, context })
        }
    }

    fn plain() -> Result<Keymap> {
        Keymap::compile(&format!("{START}+inet(evdev)\" }}; }};"))
    }

    /// The layout as other programs read it.
    pub fn text(&self) -> String {
        unsafe {
            let p = (self.x.xkb_keymap_get_as_string)(self.map, 1);
            if p.is_null() {
                return String::new();
            }
            let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned();
            libc::free(p.cast());
            s
        }
    }

    fn name(&self, key: u32) -> String {
        unsafe {
            let p = (self.x.xkb_keymap_key_get_name)(self.map, key);
            if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
        }
    }

    fn levels(&self, key: u32, group: u32) -> u32 {
        unsafe { if (self.x.xkb_keymap_num_layouts_for_key)(self.map, key) == 0 { 0 } else { (self.x.xkb_keymap_num_levels_for_key)(self.map, key, group) } }
    }

    fn syms(&self, key: u32, group: u32, level: u32) -> Vec<u32> {
        let mut p = std::ptr::null();
        unsafe {
            let n = (self.x.xkb_keymap_key_get_syms_by_level)(self.map, key, group, level, &mut p);
            (0..n.max(0) as usize).map(|i| *p.add(i)).collect()
        }
    }

    /// Modifiers that lead to this level; the plainest way.
    fn mods(&self, key: u32, group: u32, level: u32) -> Option<u32> {
        let mut all = [0u32; 16];
        let n = unsafe { (self.x.xkb_keymap_key_get_mods_for_level)(self.map, key, group, level, all.as_mut_ptr(), all.len()) };
        all[..n.min(16)].iter().copied().min_by_key(|m| (m.count_ones(), *m))
    }

    fn character(&self, sym: u32) -> Option<char> {
        unsafe { char::from_u32((self.x.xkb_keysym_to_utf32)(sym)).filter(|c| *c >= ' ' && *c != '\x7f') }
    }

    fn sym_name(&self, sym: u32) -> String {
        let mut b = [0u8; 64];
        unsafe { (self.x.xkb_keysym_get_name)(sym, b.as_mut_ptr().cast(), b.len()) };
        String::from_utf8_lossy(&b).trim_end_matches('\0').to_owned()
    }

    /// The text an app gets for this key while these modifiers and this group are on.
    fn gives(&self, key: u32, mods: u32, group: u32) -> String {
        let mut s = State::new(self);
        s.force(mods, group);
        s.text(key)
    }

    /// Ours: US with the extra characters, and how to type every character on it. Checked.
    pub fn ours() -> Result<(Keymap, HashMap<char, Stroke>)> {
        let plain = Keymap::plain()?;
        let known = |k: u32| CHROMIUM.iter().any(|r| r.contains(&(k as u8))) && k <= 255;
        let keys: Vec<(u32, String)> = INERT.iter().map(|&k| (k as u32, plain.name(k as u32))).filter(|(_, n)| !n.is_empty()).collect();
        // what holds a character where Chromium would not see it
        let empty: Vec<(u32, String)> = (8..=700).filter(|&k| plain.levels(k, 0) > 0).map(|k| (k, plain.name(k)))
            .filter(|(k, n)| (!known(*k) || BRACKETS.contains(&&**n)) && !KEEP.contains(&&**n))
            .filter(|(k, _)| (0..plain.levels(*k, 0)).any(|l| plain.syms(*k, 0, l).iter().any(|s| plain.character(*s).is_some()))).collect();
        let gone: HashSet<u32> = empty.iter().map(|e| e.0).collect();
        // (only the block everybody has counts, see below: the key beside the left Shift is missing on many keyboards)
        let on_real: HashSet<char> = BLOCK.filter(|k| known(*k) && !gone.contains(k))
            .flat_map(|k| (0..plain.levels(k, 0)).flat_map(|l| plain.syms(k, 0, l)).collect::<Vec<_>>()).filter_map(|s| plain.character(s)).collect();

        // fill group by group, the plainest levels first: Mod5, then Mod3
        let mut places: Vec<(usize, usize, usize)> = Vec::new();
        for g in 0..GROUPS {
            for wanted in [2..4, 4..8] {
                places.extend((0..keys.len()).flat_map(|i| wanted.clone().map(move |l| (g, i, l))));
            }
        }
        let mut slots: BTreeMap<(usize, usize), [Option<char>; 8]> = BTreeMap::new();
        let mut extra = characters().into_iter().filter(|c| !on_real.contains(c));
        for (g, i, l) in places {
            let Some(c) = extra.next() else { break };
            slots.entry((g, i)).or_default()[l] = Some(c);
        }
        let groups = slots.keys().map(|k| k.0 + 1).max().unwrap_or(1);

        let mut text = String::from(START);
        for g in 2..=groups {
            text += &format!("+us:{g}");
        }
        text += "+inet(evdev)\" ";
        for (i, (_, name)) in keys.iter().enumerate() {
            if !(0..groups).any(|g| slots.contains_key(&(g, i))) {
                continue;
            }
            text += &format!("replace key <{name}> {{ ");
            let parts: Vec<String> = (0..groups).map(|g| {
                let none = [None; 8];
                let s = slots.get(&(g, i)).unwrap_or(&none);
                let names: Vec<String> = s.iter().map(|c| c.map_or("NoSymbol".into(), |c| plain.sym_name(unsafe { (plain.x.xkb_utf32_to_keysym)(c as u32) }))).collect();
                format!("type[Group{0}] = \"EIGHT_LEVEL\", symbols[Group{0}] = [ {1} ]", g + 1, names.join(", "))
            }).collect();
            text += &parts.join(", ");
            text += " }; ";
        }
        for (_, name) in &empty {
            text += &format!("replace key <{name}> {{ type[Group1] = \"ONE_LEVEL\", symbols[Group1] = [ VoidSymbol ] }}; ");
        }
        text += "}; };";
        let ours = Keymap::compile(&text)?;

        // how every character is typed: real keys for what lies on them, in the first group
        let mut strokes: HashMap<char, Stroke> = HashMap::new();
        let mut find = |group: u32, keys: &mut dyn Iterator<Item = u32>| {
            for k in keys {
                for l in 0..ours.levels(k, group) {
                    let (syms, mods) = (ours.syms(k, group, l), ours.mods(k, group, l));
                    if let ([sym], Some(mods)) = (&syms[..], mods) && let Some(c) = ours.character(*sym) {
                        let s = Stroke { key: k - 8, mods, group };
                        strokes.entry(c).and_modify(|o| if o.group == group && s.mods.count_ones() < o.mods.count_ones() { *o = s }).or_insert(s);
                    }
                }
            }
        };
        find(0, &mut BLOCK.filter(|k| known(*k)));
        for g in 0..groups as u32 {
            find(g, &mut keys.iter().map(|k| k.0));
        }
        ours.check(&plain, &strokes, &gone)?;
        Ok((ours, strokes))
    }

    fn check(&self, plain: &Keymap, strokes: &HashMap<char, Stroke>, gone: &HashSet<u32>) -> Result<()> {
        for c in (' '..='~').chain(characters().into_iter().take(MUST)) {
            let s = strokes.get(&c).ok_or_else(|| anyhow!("{c:?} has no key"))?;
            if self.gives(s.key, s.mods, s.group) != c.to_string() {
                bail!("{c:?} comes out as {:?}", self.gives(s.key, s.mods, s.group));
            }
        }
        for (c, s) in strokes {
            if self.gives(s.key, s.mods, s.group) != c.to_string() {
                bail!("{c:?} comes out as {:?}", self.gives(s.key, s.mods, s.group));
            }
        }
        // every real key does what it does on any US keyboard, in every group
        for k in (9..=255u32).filter(|k| CHROMIUM.iter().any(|r| r.contains(&(*k as u8))) && !INERT.contains(&(*k as u8)) && !gone.contains(k)) {
            for g in 0..unsafe { (self.x.xkb_keymap_num_layouts)(self.map) } {
                for m in [0, 1, 2, 3, 4, 5, 8, 9, 16, 17, 64, 65] {
                    if self.gives(k - 8, m, g) != plain.gives(k - 8, m, 0) {
                        bail!("key {k} is not what it should be in group {}", g + 1);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Which keys are down and what that means, as every program on the desktop works it out for itself.
pub struct State {
    x: &'static Xkb,
    state: *mut c_void,
}

unsafe impl Send for State {}

impl Drop for State {
    fn drop(&mut self) {
        unsafe { (self.x.xkb_state_unref)(self.state) };
    }
}

impl State {
    /// (The state holds on to the layout itself.)
    pub fn new(map: &Keymap) -> State {
        State { x: map.x, state: unsafe { (map.x.xkb_state_new)(map.map) } }
    }

    pub fn key(&mut self, key: u32, down: bool) {
        unsafe { (self.x.xkb_state_update_key)(self.state, key + 8, down as c_int) };
    }

    fn force(&mut self, mods: u32, group: u32) {
        unsafe { (self.x.xkb_state_update_mask)(self.state, mods & !2, 0, mods & 2, 0, 0, group) };
    }

    fn text(&self, key: u32) -> String {
        let mut b = [0u8; 32];
        let n = unsafe { (self.x.xkb_state_key_get_utf8)(self.state, key + 8, b.as_mut_ptr().cast(), b.len()) };
        String::from_utf8_lossy(&b[..(n.max(0) as usize).min(31)]).into_owned()
    }

    /// Modifiers held, latched and locked, and the group: what the window manager wants to be told.
    pub fn mods(&self) -> (u32, u32, u32, u32) {
        unsafe {
            let m = |what| (self.x.xkb_state_serialize_mods)(self.state, what);
            (m(1), m(2), m(4), (self.x.xkb_state_serialize_layout)(self.state, 1 << 7))
        }
    }
}

/// The keys of a shortcut by their names: "ctrl+shift+t", "Return", "super+space".
pub fn keys(names: &str) -> Option<Vec<u16>> {
    // (a plus sign itself can be a key)
    let parts: Vec<&str> = if names == "+" { vec!["+"] } else { names.split('+').collect() };
    let mut out = Vec::new();
    for n in parts {
        let code = match &*n.to_lowercase() {
            "ctrl" | "control" => 29,
            "shift" => 42,
            "alt" | "option" => 56,
            "super" | "cmd" | "meta" => 125,
            "altgr" => 100,
            "return" | "enter" => 28,
            "escape" | "esc" => 1,
            "tab" => 15,
            "backspace" => 14,
            "delete" | "del" => 111,
            "insert" => 110,
            "up" => 103,
            "down" => 108,
            "left" => 105,
            "right" => 106,
            "home" => 102,
            "end" => 107,
            "page_up" | "pageup" => 104,
            "page_down" | "pagedown" => 109,
            "space" => 57,
            "print" => 99,
            "comma" => 51,
            "period" => 52,
            "slash" => 53,
            "minus" => 12,
            "equal" => 13,
            "grave" => 41,
            "bracketleft" => 26,
            "bracketright" => 27,
            "semicolon" => 39,
            "apostrophe" => 40,
            "backslash" => 43,
            "xf86audiomute" => 113,
            "xf86audiolowervolume" => 114,
            "xf86audioraisevolume" => 115,
            "xf86audionext" => 163,
            "xf86audioplay" => 164,
            "xf86audioprev" => 165,
            "xf86monbrightnessdown" => 224,
            "xf86monbrightnessup" => 225,
            "menu" => 127,
            f if f.len() > 1 && f.starts_with('f') => match f[1..].parse::<u16>().ok()? {
                n @ 1..=10 => 58 + n,
                n @ 11..=12 => 76 + n,
                _ => return None,
            },
            c if c.chars().count() == 1 => {
                const ROWS: [(u16, &str, &str); 4] = [(2, "1234567890-=", "!@#$%^&*()_+"), (16, "qwertyuiop[]", "QWERTYUIOP{}"), (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"), (43, "\\zxcvbnm,./", "|ZXCVBNM<>?")];
                let c = n.chars().next()?;
                let (code, shift) = ROWS.iter().find_map(|(from, plain, shifted)| {
                    plain.chars().position(|p| p == c).map(|i| (from + i as u16, false)).or(shifted.chars().position(|p| p == c).map(|i| (from + i as u16, !c.is_ascii_uppercase())))
                })?;
                if shift && !out.contains(&42) {
                    out.push(42);
                }
                code
            }
            _ => return None,
        };
        out.push(code);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_a_phone_types_has_a_key() {
        let (map, strokes) = Keymap::ours().unwrap();
        println!("{} characters, {} without a key: {:?}", strokes.len(), characters().iter().filter(|c| !strokes.contains_key(c)).count(),
            characters().iter().filter(|c| !strokes.contains_key(c)).collect::<String>());
        assert_eq!(strokes[&'a'], Stroke { key: 30, mods: 0, group: 0 });
        assert_eq!(strokes[&'A'], Stroke { key: 30, mods: 1, group: 0 });
        assert_eq!(strokes[&'$'], Stroke { key: 5, mods: 1, group: 0 });
        assert_eq!(strokes[&'('].key, 10);
        assert!(characters().iter().all(|c| strokes.contains_key(c)));
        // the extra ones never lie where a shortcut of the window manager could be
        for (c, s) in strokes.iter().filter(|(_, s)| INERT.contains(&((s.key + 8) as u8))) {
            assert!(s.mods & 0xa0 != 0, "{c} {s:?}");
        }
        assert!(map.text().len() > 10_000);
    }

    #[test]
    fn modifiers_add_up() {
        let (map, _) = Keymap::ours().unwrap();
        let mut s = State::new(&map);
        s.key(42, true);
        s.key(29, true);
        assert_eq!(s.mods(), (5, 0, 0, 0));
        s.key(42, false);
        s.key(29, false);
        s.key(125, true);
        assert_eq!(s.mods().0, 64);
        s.key(125, false);
        s.key(58, true);
        s.key(58, false);
        assert_eq!(s.mods(), (0, 0, 2, 0));
    }

    #[test]
    fn names_of_keys() {
        assert_eq!(keys("ctrl+shift+t"), Some(vec![29, 42, 20]));
        assert_eq!(keys("Return"), Some(vec![28]));
        assert_eq!(keys("super+space"), Some(vec![125, 57]));
        assert_eq!(keys("ctrl+?"), Some(vec![29, 42, 53]));
        assert_eq!(keys("+"), Some(vec![42, 13]));
        assert_eq!((keys("F5"), keys("f12"), keys("\\"), keys("/")), (Some(vec![63]), Some(vec![88]), Some(vec![43]), Some(vec![53])));
        assert_eq!((keys("nonsense"), keys("")), (None, None));
    }
}
