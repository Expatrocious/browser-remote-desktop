#!/usr/bin/env python3
"""Builds the remote desktop's keyboard layout: US plus a few hundred extra characters.

Why (11/24, a user request: "the whole keyboard working as normal, including $ ¥ £ € •"): the browser
remote desktop sends phone-keyboard text as characters (keysyms), and wayvnc can only type a
character that sits somewhere on its keyboard layout. Its layout was plain US, so € £ ¥ •,
accented letters and Cyrillic had no key at all. Worse, "$" and "€" also sat on two multimedia
key codes above 255 that wayvnc preferred (no Shift needed), and Chromium drops key codes it
does not know, so "$" from the phone never reached Chromium or Electron apps either.

What 11/24 taught, each rule checked below:
* Chromium (Claude, the browser, Obsidian) silently drops key codes missing from its table, and
  turns some known ones into commands no matter what character the layout puts there (the NEW
  key opened a window; CLOSE would close one). So extra characters only go on codes Chromium
  knows but gives no key code (VKEY) to: CHROMIUM_INERT, from ui/events/keycodes/dom_code_data.inc
  and dom_us_layout_data.h. All are <= 255, so X11 apps get them too.
* Terminals and apps act on real keys by position (Ghostty turned characters on Page Up, End,
  F13 into those keys), so only key codes no browser can send through noVNC are used, never real ones.
* Hyprland matches shortcuts by translating the key code through ITS OWN layout (input:kb_*, level 1)
  and comparing modifiers exactly. A character on the code that is Print there took a screenshot.
  So keys Hyprland's layout names after a bound key only carry characters on levels 3 to 8, which
  need Mod5/Mod3; no shortcut uses those modifiers.
* Up to 4 layout groups (X11's limit); wayvnc switches groups per character by itself. Groups 2+ are
  full US copies plus the extras, like a real second layout: apps look keys up in the current group
  and typed nothing from a group that held only the extra keys. The bar's layout widget ignores
  Hyprland's virtual keyboards, so the switching does not show.
* Keys Chromium drops that still hold a character (KEY_DOLLAR, KEY_EURO, ...) and the keypad ( )
  keys are emptied, so "$" "(" ")" are Shift+4/9/0 like on a real keyboard.
Only wayvnc uses this: ../start-wayvnc gives it XKB_CONFIG_EXTRA_PATH=./xkb.

Writes:  xkb/symbols/rdextra, xkb/rules/rdextra; after all checks pass: wayvnc.conf and
         ../client/keymap-extras.js (the characters, for the client's typeable check)
After editing CHARS: run this, then `systemctl --user restart wayvnc`. ../start-wayvnc also runs it
at every wayvnc start (0.4 s), so a shortcut added later (an Omarchy update) is caught: exit 0 = written
and checked, 3 = a check failed (the wrapper then starts plain US), 2 = could not check (Hyprland not
answering; the wrapper keeps the last checked layout).
"""
import ctypes as C
import json
import os
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
XKB_DIR = HERE / "xkb"
# noVNC's key tables: the installer's own copy first (../novnc), then the usual system places.
NOVNC = next((d for d in (HERE.parent / "novnc/core/input", Path("/usr/local/share/novnc/core/input"),
              Path("/usr/share/novnc/core/input"), Path("/usr/share/webapps/novnc/core/input"))
              if (d / "keysymdef.js").exists()), Path("/usr/local/share/novnc/core/input"))
CLIENT_JS = HERE.parent / "client" / "keymap-extras.js"
RULES = {"rules": "rdextra", "model": "pc105", "layout": "us", "variant": "", "options": "rdextra:extras"}
PLAIN = {"rules": "evdev", "model": "pc105", "layout": "us", "variant": "", "options": ""}
GROUPS = 4

# XKB key codes Chromium accepts (Ozone/Wayland; Electron apps such as Obsidian too): every row of
# ui/events/keycodes/dom/dom_code_data.inc (evdev column + 8; rows can span two lines), Chromium main,
# read 2026-11-24, codes <= 255.
CHROMIUM_KEYS = {
    9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35,
    36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62,
    63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
    90, 91, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 104, 105, 106, 107, 108, 110, 111, 112, 113, 114, 115,
    116, 117, 118, 119, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137,
    139, 140, 141, 142, 143, 144, 145, 146, 148, 150, 151, 152, 158, 160, 163, 164, 166, 167, 169, 171, 172,
    173, 174, 175, 176, 177, 179, 180, 181, 182, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198,
    199, 200, 201, 202, 209, 212, 214, 215, 216, 217, 218, 225, 232, 233, 235, 236, 237, 238, 239, 240, 241,
    242, 243, 252}
# ...of those, the ones Chromium gives no key code (VKEY) to (not in kDomCodeToKeyboardCodeMap of
# ui/events/keycodes/dom_us_layout_data.h), so no browser command can hang on them.
CHROMIUM_INERT = {93, 98, 99, 125, 126, 128, 137, 139, 141, 143, 144, 145, 151, 158, 160, 169, 175, 176, 177,
                  182, 187, 188, 190, 209, 215, 216, 217, 218, 235, 239, 240, 241, 242, 243, 252}

# ---- the characters, most important first (they get the plainest levels) ----
def span(a, b, skip=""):
    return "".join(chr(c) for c in range(a, b + 1) if chr(c) not in skip)

CHARS = "".join([
    # 1. what the iPhone's keyboards type (English 123 / #+= pages and their long presses, Russian)
    "€£¥•¢₩₽₹",                                   # #+= page and the $ key's long press
    "…–—°§¿¡«»‰‹›≠≈±",                           # long presses on . - 0 & ? ! " % < > = +
    "éÉèÈêÊëËáÁàÀâÂäÄãÃåÅæÆçÇíÍìÌîÎïÏñÑóÓòÒôÔöÖõÕøØœŒßúÚùÙûÛüÜÿŸ",  # letter long presses
    "āĀćĆčČēĒėĖęĘīĪįĮłŁńŃōŌśŚšŠūŪźŹżŻžŽ",
    span(0x0410, 0x044F) + "Ёё№",                 # Russian keyboard
    # 2. common extras
    "©®™×÷·¶†‡≤≥∞√−πµ½¼¾¹²³ªº",
    "ЄєІіЇїҐґЎў",                                 # Ukrainian, Belarusian
    "₺₪₫₦₱₴₸₿₡₲₵₭₮₼₾₣₤₧฿¤",                      # more currency
    "←↑→↓✓✗",
    span(0x00A0, 0x00FF, skip="­"),           # the rest of Latin-1 (no soft hyphen)
    # 3. as room allows (whatever does not fit is offered as a paste by the client)
    "‼⁄‒―∑∆∂∫∈∅∩∪≡∀∃Ω℃℉⅓⅔⅛⅜⅝⅞⁰⁴⁵⁶⁷⁸⁹",
    span(0x0100, 0x017F, skip="ĲĳĸĿŀŉſ"),          # the rest of Latin Extended-A
    "↔↕⇐⇒⇔★☆◦‣●○■□♪♫♠♣♥♦",
])
TIER1_END = "©"                                    # everything before it must fit
# The client turns these into straight quotes before typing (iOS Smart Punctuation), so they never reach wayvnc.
NORMALIZED = set("‘’‚‛′“”„‟″")
# The keypad's ( and ) keys (almost no keyboard has them) carry plain parentheses with no Shift, so
# wayvnc preferred them for "(" and ")"; terminals can treat keypad keys specially. Emptied.
KEYPAD_PARENS = {"I187", "I188"}
# helper keys behind the level 3/5 and Alt/Meta/Super/Hyper modifiers: never touched
KEEP = {"LVL3", "LVL5", "ALT", "META", "SUPR", "HYPR", "MDSW"}
SHIFT, LOCK, CONTROL, MOD1, MOD2, MOD3, MOD4, MOD5 = (1 << i for i in range(8))
REAL_MODS = (SHIFT, LOCK, CONTROL, MOD1, MOD2, MOD4)       # what a real keyboard (or a browser via noVNC) can set

# ---- libxkbcommon ----
X = C.CDLL("libxkbcommon.so.0")

class RuleNames(C.Structure):
    _fields_ = [(n, C.c_char_p) for n in ("rules", "model", "layout", "variant", "options")]

def sig(name, res, *args):
    f = getattr(X, name)
    f.restype, f.argtypes = res, list(args)

P, U32, I = C.c_void_p, C.c_uint32, C.c_int
sig("xkb_context_new", P, I)
sig("xkb_keymap_new_from_names", P, P, C.POINTER(RuleNames), I)
sig("xkb_keymap_min_keycode", U32, P)
sig("xkb_keymap_max_keycode", U32, P)
sig("xkb_keymap_num_layouts", U32, P)
sig("xkb_keymap_key_get_name", C.c_char_p, P, U32)
sig("xkb_keymap_num_layouts_for_key", U32, P, U32)
sig("xkb_keymap_num_levels_for_key", U32, P, U32, U32)
sig("xkb_keymap_key_get_syms_by_level", I, P, U32, U32, U32, C.POINTER(C.POINTER(U32)))
sig("xkb_keymap_key_get_mods_for_level", C.c_size_t, P, U32, U32, U32, C.POINTER(U32), C.c_size_t)
sig("xkb_state_new", P, P)
sig("xkb_state_unref", None, P)
sig("xkb_state_update_mask", I, P, U32, U32, U32, U32, U32, U32)
sig("xkb_state_key_get_level", U32, P, U32, U32)
sig("xkb_state_key_get_utf8", I, P, U32, C.c_char_p, C.c_size_t)
sig("xkb_state_key_get_syms", I, P, U32, C.POINTER(C.POINTER(U32)))
sig("xkb_keysym_get_name", I, U32, C.c_char_p, C.c_size_t)
sig("xkb_keysym_to_utf32", U32, U32)

def keymap(names):
    ctx = X.xkb_context_new(0)
    rn = RuleNames(*[names[k].encode() for k in ("rules", "model", "layout", "variant", "options")])
    km = X.xkb_keymap_new_from_names(ctx, C.byref(rn), 0)
    if not km:
        sys.exit(f"keymap did not compile: {names}")
    return km

def syms(km, code, layout, level):
    out = C.POINTER(U32)()
    n = X.xkb_keymap_key_get_syms_by_level(km, code, layout, level, C.byref(out))
    return tuple(out[i] for i in range(n))

def mods(km, code, layout, level):
    buf = (U32 * 16)()
    n = X.xkb_keymap_key_get_mods_for_level(km, code, layout, level, buf, 16)
    return tuple(buf[i] for i in range(n))

def levels(km, code):
    return X.xkb_keymap_num_levels_for_key(km, code, 0) if X.xkb_keymap_num_layouts_for_key(km, code) else 0

def name_of(km, code):
    return (X.xkb_keymap_key_get_name(km, code) or b"").decode()

def keysym_name(ks):
    buf = C.create_string_buffer(64)
    X.xkb_keysym_get_name(ks, buf, 64)
    return buf.value.decode()

def table(km):
    """wayvnc's lookup table (create_lookup_table): for every layout of the keymap, every key and
    level (libxkbcommon wraps a key's missing layouts), sorted by layout, keysym, key code."""
    t = []
    for layout in range(X.xkb_keymap_num_layouts(km)):
        for code in range(X.xkb_keymap_min_keycode(km), X.xkb_keymap_max_keycode(km) + 1):
            for level in range(X.xkb_keymap_num_levels_for_key(km, code, layout)):
                for s in syms(km, code, layout, level):
                    t.append((s, code, layout, level))
    t.sort(key=lambda e: (e[2], e[0], e[1]))
    return t

def wayvnc_types(km, tab, keysym, group=0):
    """What wayvnc 0.10.2 sends for a keysym with no modifiers held, its layout group being `group`
    (keyboard_feed): look in that group first, then the next ones; switch to the group it is found
    in; take the first entry whose level is the key's current level, else the first entry with the
    modifiers for its level. Returns (code, level, group, mods) or None."""
    n = X.xkb_keymap_num_layouts(km)
    for g in range(n):
        grp = (group + g) % n
        entries = [e for e in tab if e[0] == keysym and e[2] == grp]
        if entries:
            break
    else:
        return None
    st = X.xkb_state_new(km)
    try:
        X.xkb_state_update_mask(st, 0, 0, 0, 0, 0, grp)
        for e in entries:
            if X.xkb_state_key_get_level(st, e[1], grp) == e[3]:
                return (e[1], e[3], grp, 0)
    finally:
        X.xkb_state_unref(st)
    e = entries[0]
    m = mods(km, e[1], grp, e[3])
    return (e[1], e[3], grp, m[0] if m else 0)

def state_syms(km, code, depressed, locked=0, group=0):
    st = X.xkb_state_new(km)
    try:
        X.xkb_state_update_mask(st, depressed, 0, locked, 0, 0, group)
        out = C.POINTER(U32)()
        n = X.xkb_state_key_get_syms(st, code, C.byref(out))
        return tuple(out[i] for i in range(n))
    finally:
        X.xkb_state_unref(st)

def app_sees(km, code, modmask, group=0):
    """The text an app gets for that key with those modifiers and group (what Hyprland passes on)."""
    st = X.xkb_state_new(km)
    try:
        X.xkb_state_update_mask(st, modmask, 0, 0, 0, 0, group)
        buf = C.create_string_buffer(64)
        X.xkb_state_key_get_utf8(st, code, buf, 64)
        return buf.value.decode("utf-8", "replace")
    finally:
        X.xkb_state_unref(st)

# ---- noVNC: which keysym each character is sent as, and which key codes a browser can send ----
CODEPOINTS = {int(a, 16): int(b, 16) for a, b in re.findall(r"(0x[0-9a-f]+):\s*(0x[0-9a-f]+)", (NOVNC / "keysymdef.js").read_text())}

def novnc_keysym(ch):
    u = ord(ch)
    if 0x20 <= u <= 0xff:
        return u
    return CODEPOINTS.get(u, 0x01000000 | u)

REACHABLE = {int(x) + 8 for x in re.findall(r"linux:(\d+)", (NOVNC / "xtscancodes.js").read_text())}

# ---- Hyprland: its shortcuts and the layout it translates key codes with for them ----
def live_binds():
    """{(key name lowercased, modmask)} for every active shortcut (hyprctl binds); key codes bound
    by number appear as ("code:NN", modmask)."""
    try:
        binds = json.loads(subprocess.run(["hyprctl", "binds", "-j"], capture_output=True, text=True, timeout=10).stdout)
    except Exception as e:
        print(f"cannot read Hyprland's shortcuts (hyprctl binds): {e}", file=sys.stderr)
        sys.exit(2)
    pairs = set()
    for b in binds:
        key = str(b.get("key", ""))
        pairs.add((key.lower(), int(b.get("modmask", 0))))
        if b.get("keycode"):
            pairs.add((f"code:{int(b['keycode'])}", int(b.get("modmask", 0))))
    return pairs

def config_bind_names():
    """Key names and codes in Omarchy's and your Hyprland config (catches shortcuts not loaded right now)."""
    codes, names = set(range(10, 20)), set()            # workspaces/panels: code:(n + 9)
    for d in (Path("/usr/share/omarchy/default/hypr"), Path.home() / ".config/hypr"):
        if d.exists():
            for f in d.rglob("*"):
                if f.is_file() and f.suffix in (".lua", ".conf"):
                    txt = f.read_text(errors="ignore")
                    codes |= {int(x) for x in re.findall(r"code:(\d+)", txt)}
                    for combo in re.findall(r'"([A-Za-z0-9_ +:]+)"', txt):
                        names |= {p.lower() for p in re.split(r"[+,\s]+", combo) if p}
    return codes, names

def translation_keymap():
    def opt(name):
        out = subprocess.run(["hyprctl", "getoption", f"input:{name}"], capture_output=True, text=True, timeout=10).stdout
        m = re.search(r"^str:[ \t]*(.*)$", out, re.M)
        v = m.group(1).strip() if m else ""
        return "" if v == "[[EMPTY]]" else v
    names = {k: opt("kb_" + k) for k in ("rules", "model", "layout", "variant", "options")}
    ctx = X.xkb_context_new(0)
    rn = RuleNames(*[names[k].encode() for k in ("rules", "model", "layout", "variant", "options")])
    km = X.xkb_keymap_new_from_names(ctx, C.byref(rn), 0)
    if not km:
        print(f"cannot compile Hyprland's own layout {names}", file=sys.stderr)
        sys.exit(2)
    return km, names

def main():
    os.environ["XKB_CONFIG_EXTRA_PATH"] = str(XKB_DIR)
    plain = keymap(PLAIN)
    live = live_binds()
    cfg_codes, cfg_names = config_bind_names()
    bound_names = cfg_names | {k for k, _ in live}
    bound_codes = cfg_codes | {int(k[5:]) for k, _ in live if k.startswith("code:") and k[5:].isdigit()}
    hypr_km, hypr_cfg = translation_keymap()

    def hypr_sym(code):                                  # what Hyprland's shortcut matching sees for a key code
        st = X.xkb_state_new(hypr_km)
        try:
            out = C.POINTER(U32)()
            n = X.xkb_state_key_get_syms(st, code, C.byref(out))
            return keysym_name(out[0]) if n == 1 else ""
        finally:
            X.xkb_state_unref(st)

    # keys for the extra characters: never sent by a browser, inert in Chromium, not bound by number
    keys = []                                            # (code, name, low): low = levels 3-8 only
    for code in sorted(CHROMIUM_INERT):
        name = name_of(plain, code)
        if not name or name in KEEP or code in REACHABLE or code in bound_codes:
            continue
        low = hypr_sym(code).lower() in bound_names and bool(hypr_sym(code))
        keys.append((code, name, low))

    # keys Chromium drops that hold a character, and the keypad parentheses: emptied
    emptied = []
    for code in range(8, X.xkb_keymap_max_keycode(plain) + 1):
        if (code in CHROMIUM_KEYS and name_of(plain, code) not in KEYPAD_PARENS) or not levels(plain, code) or name_of(plain, code) in KEEP:
            continue
        if any(X.xkb_keysym_to_utf32(s) for lvl in range(levels(plain, code)) for s in syms(plain, code, 0, lvl)):
            emptied.append((code, name_of(plain, code)))
    emptied_codes = {c for c, _ in emptied}

    # characters -> keysyms (as noVNC sends them); those already on a real key stay there
    base_syms = {s for code in REACHABLE - emptied_codes for lvl in range(levels(plain, code)) for s in syms(plain, code, 0, lvl)}
    seen, todo, on_real_keys = set(), [], []
    for ch in CHARS:
        if ch in seen or ch in NORMALIZED:
            continue
        seen.add(ch)
        ks = novnc_keysym(ch)
        (on_real_keys if ks in base_syms else todo).append((ch, ks))

    # fill group by group, plainest levels first (1-2 without modifiers or with Shift, 3-4 with Mod5, 5-8 with Mod3)
    slots = {(c, g): [None] * 8 for c, _, _ in keys for g in range(GROUPS)}
    order = []
    for g in range(GROUPS):
        order += [((c, g), (0, 1)) for c, _, low in keys if not low]
        order += [((c, g), (2, 3)) for c, _, _ in keys]
        order += [((c, g), (4, 5, 6, 7)) for c, _, _ in keys]
    it = iter(todo)
    for slot, lvls in order:
        for lvl in lvls:
            nxt = next(it, None)
            if nxt is None:
                break
            slots[slot][lvl] = nxt
    left = list(it)
    placed = {v[0] for lv in slots.values() for v in lv if v}
    todo = [(ch, ks) for ch, ks in todo if ch in placed]
    tier1 = set(CHARS[:CHARS.index(TIER1_END)])
    if any(ch in tier1 for ch, _ in left):
        print(f"not even the iPhone's characters fit: {''.join(ch for ch, _ in left if ch in tier1)}", file=sys.stderr)
        sys.exit(3)

    # group 1 rides on the option (after inet(evdev), so it wins there); groups 2-4 are extra layouts
    # us,rdextra(g2),rdextra(g3)...: an option's symbols are pinned to group 1 by libxkbcommon.
    head = ["// Extra characters for the remote desktop's keyboard (wayvnc only).",
            "// Generated by keymap/make-keymap.py; edit CHARS there, not this file."]
    sections = {g: [] for g in range(GROUPS)}
    for c, name, low in keys:
        own = syms(plain, c, 0, 0) if levels(plain, c) else ()
        for g in range(GROUPS):
            lv = slots[(c, g)]
            n = max((i + 1 for i, v in enumerate(lv) if v), default=0)
            if not n:
                continue
            width = 4 if n <= 4 else 8
            names = [keysym_name(v[1]) if v else "NoSymbol" for v in lv[:width]]
            if low:                                       # where Hyprland looks for shortcuts: its own symbol
                names[0] = names[1] = keysym_name(own[0]) if own else "NoSymbol"
            sections[g].append(f'    key <{name}> {{ type[Group1] = "{"FOUR" if width == 4 else "EIGHT"}_LEVEL", '
                               f'symbols[Group1] = [ {", ".join(names)} ] }};   // {"".join(v[0] if v else "." for v in lv[:width])}')
    for code, name in emptied:
        sections[0].append(f'    key <{name}> {{ type[Group1] = "ONE_LEVEL", symbols[Group1] = [ VoidSymbol ] }};   // emptied (code {code})')
    groups_used = 1 + max((g for g in range(1, GROUPS) if sections[g]), default=0)
    body = head + ["default partial alphanumeric_keys", 'xkb_symbols "extras" {'] + sections[0] + ["};"]
    for g in range(1, groups_used):
        # a full US copy, like a real second layout: apps look a key up in the current group, and a
        # group holding only the extra keys left every ordinary key empty there (11/24: Ghostty typed
        # nothing, not even Ctrl+D, once wayvnc switched to a sparse group 2)
        body += ["", "partial alphanumeric_keys", f'xkb_symbols "g{g + 1}" {{', '    include "us(basic)"',
                 f'    name[Group1] = "Remote desktop extras {g + 1}";'] + sections[g] + ["};"]
    (XKB_DIR / "symbols").mkdir(parents=True, exist_ok=True)
    (XKB_DIR / "rules").mkdir(parents=True, exist_ok=True)
    (XKB_DIR / "symbols" / "rdextra").write_text("\n".join(body) + "\n", encoding="utf-8")
    (XKB_DIR / "rules" / "rdextra").write_text(
        "// The remote desktop keyboard (wayvnc): the system evdev rules plus one option that adds\n"
        "// the extra characters of group 1. Generated by make-keymap.py.\n"
        "! include %S/evdev\n\n"
        "! option = symbols\n"
        "  rdextra:extras = +rdextra(extras)\n", encoding="utf-8")
    RULES["layout"] = ",".join(["us"] + ["rdextra"] * (groups_used - 1))
    RULES["variant"] = ",".join([""] + [f"g{g + 1}" for g in range(1, groups_used)]) if groups_used > 1 else ""

    # ---- checks ----
    new = keymap(RULES)
    tab = table(new)
    n_groups = X.xkb_keymap_num_layouts(new)
    problems = []
    # 1. every key a browser can send behaves as on plain US, in every group, under every real-modifier combination
    combos = [sum(m for i, m in enumerate(REAL_MODS) if bits >> i & 1) for bits in range(1 << len(REAL_MODS))]
    for code in sorted(REACHABLE - emptied_codes):
        bad = next(((g, mm) for g in range(n_groups) for mm in combos
                    if state_syms(plain, code, mm & ~LOCK, mm & LOCK) != state_syms(new, code, mm & ~LOCK, mm & LOCK, g)), None)
        if bad:
            problems.append(f"key {code} <{name_of(new, code)}> differs in group {bad[0] + 1} with modifiers 0x{bad[1]:02x}")
    # 2. every ASCII and extra character, typed from any group wayvnc may be in: right text, a key Chromium
    #    takes (extras: an inert one), never a key a browser can send, never a Hyprland shortcut
    ok = {"ascii": 0, "extra": 0}
    for kind, items in (("ascii", [(chr(u), u) for u in range(0x20, 0x7f)]), ("extra", todo + on_real_keys)):
        for ch, ks in items:
            fault = None
            for start in range(n_groups):
                how = wayvnc_types(new, tab, ks, start)
                got = app_sees(new, how[0], how[3], how[2]) if how else None
                if got != ch:
                    fault = f"from group {start + 1}: wayvnc sends {how}, app would get {got!r}"
                elif how[0] not in CHROMIUM_KEYS or how[0] > 255:
                    fault = f"on key {how[0]}, which Chromium drops"
                elif (ch, ks) in todo and (how[0] not in CHROMIUM_INERT or how[0] in REACHABLE):
                    fault = f"on key {how[0]}, a real key or one Chromium acts on"
                elif (hypr_sym(how[0]).lower(), how[3]) in live or (f"code:{how[0]}", how[3]) in live:
                    fault = f"key {how[0]} with modifiers 0x{how[3]:02x} is Hyprland's shortcut {hypr_sym(how[0])}"
                if fault:
                    break
            if fault:
                problems.append(f"{ch!r}: {fault}")
            else:
                ok[kind] += 1
    moved = [chr(u) for u in range(0x20, 0x7f)
             if wayvnc_types(plain, table(plain), u) != wayvnc_types(new, tab, u)]
    used_levels = sorted({(how[2] + 1, how[1] + 1) for how in (wayvnc_types(new, tab, ks) for _, ks in todo) if how})
    print(f"Hyprland translates with {hypr_cfg['layout']} ({hypr_cfg['options']}); {len(live)} live shortcuts")
    print(f"keys: {len(keys)} ({sum(1 for k in keys if k[2])} only on levels 3-8) | groups: {n_groups} | "
          f"emptied: {[n for _, n in emptied]} | (group, level) pairs used: {len(used_levels)}")
    print(f"extra characters: {len(todo)} placed + {len(on_real_keys)} already on real keys | ASCII typed differently: {moved}")
    print(f"left to the paste fallback ({len(left)}): {''.join(ch for ch, _ in left)}")
    print(f"real keys unchanged in every group under all {len(combos)} modifier combinations: "
          f"{len(REACHABLE - emptied_codes) - len([p for p in problems if p.startswith('key ')])}/{len(REACHABLE - emptied_codes)} "
          f"(left out on purpose: keypad parentheses {sorted(REACHABLE & emptied_codes)}) | ASCII right and safe: "
          f"{ok['ascii']}/95 | extra characters right and safe: {ok['extra']}/{len(todo) + len(on_real_keys)}")
    if problems:
        print("PROBLEMS (wayvnc.conf and the client list were not written):\n  " + "\n  ".join(problems[:40]))
        sys.exit(3)
    (HERE / "wayvnc.conf").write_text(
        "# wayvnc keyboard for the browser remote desktop (generated by make-keymap.py):\n"
        "# the US layout plus extra characters; real keys behave exactly as before.\n"
        + "".join(f"xkb_{k}={v}\n" for k, v in RULES.items() if v), encoding="utf-8")
    typeable = "".join(ch for ch, _ in todo + on_real_keys)
    CLIENT_JS.write_text(
        "// Generated by ../keymap/make-keymap.py. Characters the desktop's keyboard can type besides\n"
        "// plain ASCII (wayvnc finds them on extra keys); anything else is offered as a paste.\n"
        f"export const EXTRAS = new Set(Array.from({json.dumps(typeable, ensure_ascii=False)}));\n", encoding="utf-8")
    print(f"all checks passed; wrote wayvnc.conf and {CLIENT_JS}")

if __name__ == "__main__":
    main()
