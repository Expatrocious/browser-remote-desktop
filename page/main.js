import { Film } from './decode.js';
import { Link } from './link.js';
import { Screen } from './screen.js';
import { Sender } from './send.js';

const film = new Film();
const link = new Link(() => Film.kinds());
const screen = new Screen();
const send = new Sender(link);

link.behind = () => film.behind;
link.on('film', (a) => { film.film(a); screen.film(a); screen.look(0, 0, screen.fit); });
link.on('picture', (p) => film.picture(p));
link.on('state', (s) => { if (s === 'login') location.replace('/login'); });
film.on('frame', (f, p) => screen.show(f, p));
film.on('trouble', (e, n) => { link.say({ do: 'note', say: `decoder: ${e.message}` }); if (n < 8) link.say({ do: 'again' }); });
screen.on('box', () => { if (screen.size.w) screen.look(0, 0, screen.fit); });
window.rd = { film, link, screen, send };
link.start();
