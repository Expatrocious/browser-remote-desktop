// Keys: of a real keyboard, of a Mac's, of a phone's; and the buttons that stand in for keys.
import { Checks, LAPTOP, PHONE, desktopPage, key, names, press, sleep, withBoth } from './check.mjs';

const MAC = `Object.defineProperty(navigator, 'userAgent', { get: () => 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.4 Safari/605.1.15' });`;
const pasteEvent = (text, files = []) => { const d = new DataTransfer(); if (text) d.setData('text/plain', text); for (const [n, t, size] of files) d.items.add(new File([new Uint8Array(size)], n, { type: t })); document.body.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); };

await withBoth(6202, async (s, b) => { await Promise.all([real(s, b), mac(s, b), phone(s, b), glass(s, b)]); });

async function real(s, b) {
  const c = new Checks('a real keyboard'), p = await desktopPage(b, s, LAPTOP);
  await press(p, 'KeyA', 'a', { text: 'a' });
  c.is('a letter goes by its place', await p.did(), [['down', 30], ['up', 30]]);
  await key(p, 'down', 'ShiftLeft', 'Shift', { mods: 8 }); await press(p, 'KeyA', 'A', { mods: 8, text: 'A' }); await key(p, 'up', 'ShiftLeft', 'Shift');
  c.is('with Shift', await p.did(), [['down', 42], ['down', 30], ['up', 30], ['up', 42]]);
  await key(p, 'down', 'ControlLeft', 'Control', { mods: 2 }); await press(p, 'KeyS', 's', { mods: 2 }); await key(p, 'up', 'ControlLeft', 'Control');
  c.is('Ctrl+S', await p.did(), [['down', 29], ['down', 31], ['up', 31], ['up', 29]]);
  await key(p, 'down', 'KeyX', 'x', { text: 'x' }); for (let i = 0; i < 5; i++) await key(p, 'down', 'KeyX', 'x', { text: 'x', repeat: true }); await key(p, 'up', 'KeyX', 'x');
  c.is('a held key is held there, not pressed again and again', await p.did(), [['down', 45], ['up', 45]]);
  for (const [code, k, n] of [['F5', 'F5', 63], ['ArrowUp', 'ArrowUp', 103], ['Escape', 'Escape', 1], ['Tab', 'Tab', 15], ['Enter', 'Enter', 28], ['Backspace', 'Backspace', 14], ['NumpadEnter', 'Enter', 96], ['AltRight', 'AltGraph', 100], ['PrintScreen', 'PrintScreen', 99], ['AudioVolumeUp', 'AudioVolumeUp', 115]]) {
    await press(p, code, k);
    c.is(code, await p.did(), [['down', n], ['up', n]]);
  }
  await press(p, 'KeyY', 'z', { text: 'z' });
  c.is('a German keyboard: what it writes counts', await p.did(), [['text', 'z']]);
  await press(p, 'KeyA', 'ф', { text: 'ф' });
  c.is('a Russian one', await p.did(), [['text', 'ф']]);
  await press(p, 'Semicolon', 'é', { text: 'é' });
  c.is('a French one', await p.did(), [['text', 'é']]);
  await key(p, 'down', 'ControlLeft', 'Control', { mods: 2 }); await press(p, 'KeyY', 'z', { mods: 2 }); await key(p, 'up', 'ControlLeft', 'Control');
  c.is('but shortcuts go by their place', await p.did(), [['down', 29], ['down', 21], ['up', 21], ['up', 29]]);
  await key(p, 'down', 'KeyW', 'w', { text: 'w' });
  await p.run(() => window.dispatchEvent(new Event('blur')));
  c.is('another window comes in front: everything is let go', await p.did(), [['down', 17], ['allUp']]);
  await key(p, 'up', 'KeyW', 'w');
  c.is('and the key that comes up later is not sent again', await p.did(), []);
  // the picture's own shortcuts
  await key(p, 'down', 'ControlLeft', 'Control', { mods: 2 }); await key(p, 'down', 'AltLeft', 'Alt', { mods: 3 }); await p.did();
  await press(p, 'Equal', '=', { mods: 3 }); await press(p, 'Equal', '=', { mods: 3 }); await p.still();
  c.is('Ctrl+Alt+= makes the picture larger', await p.run(() => Math.round(rd.screen.zoom * 100) / 100), 1.5);
  await press(p, 'Minus', '-', { mods: 3 }); await p.still();
  c.is('Ctrl+Alt+− smaller', await p.run(() => Math.round(rd.screen.zoom * 100) / 100), 1.25);
  await press(p, 'Digit0', '0', { mods: 3 }); await p.still();
  c.is('Ctrl+Alt+0 shows all', await p.run(() => rd.screen.zoom), 1);
  await press(p, 'KeyZ', 'z', { mods: 3 }); await p.still();
  c.ok('Ctrl+Alt+Z goes back to where it was larger', await p.run(() => rd.screen.zoom > 1.2));
  await press(p, 'KeyZ', 'z', { mods: 3 }); await p.still();
  c.is('and none of it goes to the desktop', names(await p.did(), ['move']), []);
  await key(p, 'up', 'AltLeft', 'Alt', { mods: 2 }); await key(p, 'up', 'ControlLeft', 'Control'); await p.did();
  // another meaning
  await p.run(() => rd.settings.set('keymap', { CapsLock: 'Escape', AltLeft: 'None' }));
  await press(p, 'CapsLock', 'CapsLock'); await press(p, 'AltLeft', 'Alt', { mods: 1 });
  c.is('Caps Lock as Esc, and Alt as nothing', await p.did(), [['down', 1], ['up', 1]]);
  await p.run(() => rd.settings.set('keymap', {}));
  // pasting
  const paste = async (e) => { await key(p, 'down', 'ControlLeft', 'Control', { mods: 2 }); await key(p, 'down', 'KeyV', 'v', { mods: 2 }); if (e) await p.run(pasteEvent, ...e); await sleep(70); await key(p, 'up', 'KeyV', 'v', { mods: 2 }); await key(p, 'up', 'ControlLeft', 'Control'); return p.settled(20); };
  c.is('Ctrl+V: what was copied here goes over first', await paste(['from here']), [['down', 29], ['clip', 'from here', [29, 47]], ['up', 29]]);
  c.is('the second time the keys are enough', await paste(['from here']), [['down', 29], ['down', 47], ['up', 47], ['up', 29]]);
  c.is('a picture, too', await paste(['', [['a.png', 'image/png', 900]]]), [['down', 29], ['post', 'image/png', 900, [29, 47]], ['up', 29]]);
  c.is('if the browser shows nothing, the keys go over', await paste(null), [['down', 29], ['down', 47], ['up', 47], ['up', 29]]);
  c.is('a long text goes another way', await paste(['x'.repeat(20000)]), [['down', 29], ['post', 'text/plain', 20000, [29, 47]], ['up', 29]]);
  // the menu is open: its own fields are written in, and nothing goes over
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.clipboard); document.querySelectorAll('#menu textarea')[1].focus(); });
  await press(p, 'KeyA', 'a', { text: 'a' });
  c.is('what is written in the menu stays here', [await p.did(), await p.run(() => document.activeElement.value)], [[], 'a']);
  await press(p, 'Escape', 'Escape'); await sleep(20);
  c.is('Esc goes one step back', await p.run(() => [rd.menu.shown, rd.menu.pages.length]), [true, 1]);
  await press(p, 'Escape', 'Escape');
  c.is('and then closes it', await p.run(() => rd.menu.shown), false);
  c.is('neither goes over', await p.did(), []);
  c.is('no errors', p.errors, []);
  c.end();
}

async function mac(s, b) {
  const c = new Checks('a Mac’s keyboard'), p = await desktopPage(b, s, LAPTOP, { before: MAC });
  await key(p, 'down', 'MetaLeft', 'Meta', { mods: 4 });
  await key(p, 'down', 'KeyC', 'c', { mods: 4 });                  // (no keyup comes for it on a Mac)
  await key(p, 'down', 'KeyT', 't', { mods: 4 });
  await key(p, 'up', 'MetaLeft', 'Meta');
  c.is('Cmd+C, Cmd+T: pressed and let go at once, for a Mac never says so', await p.did(), [['down', 125], ['down', 46], ['up', 46], ['down', 20], ['up', 20], ['up', 125]]);
  await key(p, 'down', 'AltLeft', 'Alt', { mods: 1 }); await press(p, 'KeyE', '€', { mods: 1 }); await key(p, 'up', 'AltLeft', 'Alt');
  c.is('Option is Alt', await p.did(), [['down', 56], ['down', 18], ['up', 18], ['up', 56]]);
  await key(p, 'down', 'CapsLock', 'CapsLock');
  c.is('Caps Lock, which a Mac tells of only once', await p.did(), [['down', 58], ['up', 58]]);
  await key(p, 'down', 'MetaLeft', 'Meta', { mods: 4 }); await key(p, 'down', 'KeyV', 'v', { mods: 4 }); await p.run(pasteEvent, 'copied on the Mac'); await sleep(60); await key(p, 'up', 'MetaLeft', 'Meta');
  c.is('Cmd+V pastes what was copied here', await p.did(), [['down', 125], ['clip', 'copied on the Mac', [125, 47]], ['up', 125]]);
  await p.run(() => rd.settings.set('keymap', { MetaLeft: 'Control', ControlLeft: 'Super' }));
  await key(p, 'down', 'MetaLeft', 'Meta', { mods: 4 }); await key(p, 'down', 'KeyC', 'c', { mods: 4 }); await key(p, 'up', 'MetaLeft', 'Meta');
  c.is('Cmd as Ctrl, if you like it so', await p.did(), [['down', 29], ['down', 46], ['up', 46], ['up', 29]]);
  await key(p, 'down', 'MetaLeft', 'Meta', { mods: 4 }); await key(p, 'down', 'KeyV', 'v', { mods: 4 }); await p.run(pasteEvent, 'another'); await sleep(60); await key(p, 'up', 'MetaLeft', 'Meta');
  c.is('pasting follows it', await p.did(), [['down', 29], ['clip', 'another', [29, 47]], ['up', 29]]);
  c.is('no errors', p.errors, []);
  c.end();
}

async function phone(s, b) {
  const c = new Checks('a phone’s keyboard'), p = await desktopPage(b, s, PHONE);
  await p.run(() => rd.keys.show());
  c.ok('it is open', await p.run(() => rd.keys.open && rd.tabs.type.classList.contains('open')));
  await p.say('Input.insertText', { text: 'Hello' });
  c.is('what it writes arrives as it is', await p.did(), [['text', 'Hello']]);
  await press(p, 'KeyQ', 'a', { text: 'a' });
  c.is('the place a phone makes up for a letter does not count', await p.did(), [['text', 'a']]);
  await p.say('Input.insertText', { text: '“It’s”' });
  c.is('curly quotes become straight ones', await p.did(), [['text', '"It\'s"']]);
  await press(p, 'Backspace', 'Backspace');
  c.is('delete', await p.did(), [['down', 14], ['up', 14]]);
  await press(p, 'Enter', 'Enter', { text: '\r' });
  c.is('return', await p.did(), [['down', 28], ['up', 28]]);
  c.ok('there is always something to delete', await p.run(() => document.querySelector('#typing').value.length >= 50));
  // a keyboard that tells of keys only as input
  await p.run(() => { const t = document.querySelector('#typing'); for (const [k, d] of [['deleteContentBackward'], ['insertParagraph'], ['deleteWordBackward'], ['insertText', 'x'], ['historyUndo'], ['insertFromPaste', 'pasted']]) t.dispatchEvent(new InputEvent('beforeinput', { inputType: k, data: d ?? null, bubbles: true, cancelable: true })); });
  c.is('and as input alone', await p.did(), [['down', 14], ['up', 14], ['down', 28], ['up', 28], ['down', 29], ['down', 14], ['up', 14], ['up', 29], ['text', 'x'], ['clip', 'pasted', [125, 47]]]);
  await p.say('Input.imeSetComposition', { text: 'に', selectionStart: 1, selectionEnd: 1 });
  c.is('what is still being composed waits', await p.did(), []);
  await p.say('Input.insertText', { text: '日本' });
  await sleep(40);
  c.is('until it is done', names(await p.did()), ['text']);
  await p.say('Input.insertText', { text: 'ok 😀' });
  c.is('an emoji is tried as well', await p.did(), [['text', 'ok 😀']]);
  await c.soon('and, being on no key, offered for pasting', () => p.run(() => document.querySelector('#toast.on.acts')?.textContent.includes('😀')));
  await p.run(() => document.querySelector('#toast button').click());
  await c.soon('which works', async () => JSON.stringify(await p.did()).includes('["clip","😀"'));
  // modifiers that stay
  await p.run(() => { rd.settings.set('keysbar', true); });
  const tap = async (t) => { const [x, y] = await p.run((t) => { const r = [...document.querySelectorAll('#keys button')].find((b) => b.textContent === t || b.getAttribute('aria-label') === t).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }, t); await p.touch('touchStart', [[x, y]]); await sleep(15); await p.touch('touchEnd', []); };
  await p.did();
  await tap('Ctrl'); await p.say('Input.insertText', { text: 'c' }); await p.say('Input.insertText', { text: 'd' });
  c.is('Ctrl from the row goes with the next letter only', await p.did(), [['down', 29], ['text', 'c'], ['up', 29], ['text', 'd']]);
  await sleep(400); await tap('Ctrl'); await tap('Ctrl');
  await p.say('Input.insertText', { text: 'x' }); await p.say('Input.insertText', { text: 'y' });
  c.is('tapped twice it stays', names(await p.did()), ['down', 'text', 'up', 'down', 'text', 'up']);
  await tap('Ctrl'); await p.say('Input.insertText', { text: 'z' });
  c.is('until it is tapped again', await p.did(), [['text', 'z']]);
  await tap('Super'); await tap('Tab');
  c.is('Super and a key of the row', await p.did(), [['down', 125], ['down', 15], ['up', 15], ['up', 125]]);
  c.ok('the keyboard stayed open all the while', await p.run(() => rd.keys.open));
  await p.run(() => rd.keys.hide());
  c.ok('and closes', !await p.run(() => rd.keys.open));
  c.is('no errors', p.errors, []);
  c.end();
}

async function glass(s, b) {
  const c = new Checks('keys on the glass'), p = await desktopPage(b, s, PHONE, { settings: { arrows: true, keysbar: true } });
  const at = (q) => p.run((q) => { const r = document.querySelector(q).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }, q);
  const up = await at('#arrows .up');
  await p.touch('touchStart', [up]); await sleep(150);
  c.is('an arrow is held as long as the finger', [await p.did(), await p.run(() => document.querySelector('#arrows .up').classList.contains('held'))], [[['down', 103]], true]);
  await p.touch('touchEnd', []);
  c.is('and let go with it', await p.settled(20), [['up', 103]]);
  // pushed somewhere else
  const grip = await at('#arrows .grip'), before = await p.run(() => document.querySelector('#arrows').getBoundingClientRect().x);
  await p.touch('touchStart', [grip]); for (let i = 1; i <= 6; i++) await p.touch('touchMove', [[grip[0] - 60 * i, grip[1] - 20 * i]]); await p.touch('touchEnd', []);
  const after = await p.run(() => { const r = document.querySelector('#arrows').getBoundingClientRect(); return [r.x, r.y, r.right, r.bottom]; });
  c.ok('they can be pushed somewhere else', Math.abs(before - after[0] - 360) < 3, [before, after]);
  await p.touch('touchStart', [await at('#arrows .grip')]); await p.touch('touchMove', [[-500, 2000]]); await p.touch('touchEnd', []);
  const edge = await p.run(() => { const r = document.querySelector('#arrows').getBoundingClientRect(), k = document.querySelector('#keys').getBoundingClientRect(); return [r.x >= 0, r.bottom <= k.top]; });
  c.is('never off the glass, nor under the row of keys', edge, [true, true]);
  c.is('and nothing of that is pressed there', await p.settled(20), []);
  await p.say('Page.reload'); await p.wait('the picture again', () => window.rd?.screen.newest?.shown);
  c.ok('where they were put they stay', await p.run(() => document.querySelector('#arrows').getBoundingClientRect().x < 30 && document.querySelector('#keys').classList.contains('on')));
  const x = await at('#arrows .x'); await p.touch('touchStart', [x]); await p.touch('touchEnd', []);
  c.ok('and can be hidden', await p.run(() => !document.querySelector('#arrows').classList.contains('on') && !rd.settings.get('arrows')));
  c.is('no errors', p.errors, []);
  c.end();
}
