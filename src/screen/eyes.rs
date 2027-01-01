//! Looking at the desktop: asks the window manager for the picture of a monitor, every time it has drawn a new one,
//! copied by the graphics chip into memory of ours. Nothing is asked for while nobody looks.

use super::gpu::{Dmabuf, Gpu, Texture, fourcc};
use anyhow::{Context as _, Result, anyhow, bail};
use std::os::fd::{AsFd, AsRawFd};
use std::rc::Rc;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_output, wl_output::WlOutput, wl_registry, wl_registry::WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_image_capture_source_v1::ExtImageCaptureSourceV1, ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{self, ZwpLinuxBufferParamsV1}, zwp_linux_dmabuf_v1::{self, ZwpLinuxDmabufV1},
};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1, zxdg_output_v1::{self, ZxdgOutputV1},
};

/// A monitor as the window manager describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub description: String,
    /// its picture in pixels, as it stands on the desk (turned monitors included)
    pub size: (u32, u32),
    /// its place in the layout, in the units windows are measured in
    pub at: (i32, i32),
    pub logical: (i32, i32),
}

struct Output {
    global: u32,
    wl: WlOutput,
    xdg: Option<ZxdgOutputV1>,
    mode: (i32, i32),
    turned: bool,
    about: Monitor,
}

/// The picture being taken.
struct Look {
    session: ExtImageCopyCaptureSessionV1,
    source: ExtImageCaptureSourceV1,
    size: (u32, u32),
    formats: Vec<(u32, Vec<u64>)>,
    device: Option<u64>,
    /// the window manager has said what the memory must look like
    told: bool,
    frame: Option<ExtImageCopyCaptureFrameV1>,
}

struct Memory {
    wl: WlBuffer,
    texture: Texture,
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.wl.destroy();
    }
}

#[derive(Default)]
struct Happened {
    ready: bool,
    failed: bool,
    stopped: bool,
    outputs: bool,
}

struct State {
    outputs: Vec<Output>,
    copy: ExtImageCopyCaptureManagerV1,
    sources: ExtOutputImageCaptureSourceManagerV1,
    dmabuf: ZwpLinuxDmabufV1,
    xdg: Option<ZxdgOutputManagerV1>,
    look: Option<Look>,
    happened: Happened,
}

pub struct Eyes {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    gpu: Option<(Option<u64>, Rc<Gpu>)>,
    /// The newest whole picture lies in one of them, the next one is copied into the other.
    memory: Vec<Memory>,
    newest: Option<usize>,
    pub watching: Option<String>,
    size: (u32, u32),
    /// A picture could not be taken: not again before this time.
    rest: Option<std::time::Instant>,
}

/// What came of waiting for the window manager.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    /// There is a newer picture.
    pub picture: bool,
    /// Monitors came, went or changed.
    pub monitors: bool,
    /// The monitor we look at is gone, or its picture has another size now: what was built for it is of no use any more.
    pub other: bool,
}

impl Eyes {
    pub fn open(conn: Connection) -> Result<Eyes> {
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let what = "this window manager can't share its screen with us";
        let mut state = State {
            outputs: Vec::new(),
            copy: globals.bind(&qh, 1..=1, ()).context(what)?,
            sources: globals.bind(&qh, 1..=1, ()).context(what)?,
            dmabuf: globals.bind(&qh, 3..=3, ()).context(what)?,
            xdg: globals.bind(&qh, 2..=3, ()).ok(),
            look: None,
            happened: Happened::default(),
        };
        for g in globals.contents().clone_list() {
            if g.interface == WlOutput::interface().name {
                state.add(globals.registry(), g.name, g.version, &qh);
            }
        }
        queue.roundtrip(&mut state)?;
        queue.roundtrip(&mut state)?;
        state.happened = Happened::default();
        Ok(Eyes { conn, queue, state, gpu: None, memory: Vec::new(), newest: None, watching: None, size: (0, 0), rest: None })
    }

    pub fn monitors(&self) -> Vec<Monitor> {
        self.state.outputs.iter().filter(|o| !o.about.name.is_empty()).map(|o| o.about.clone()).collect()
    }

    pub fn monitor(&self) -> Option<Monitor> {
        self.state.outputs.iter().find(|o| Some(&o.about.name) == self.watching.as_ref()).map(|o| o.about.clone())
    }

    /// Looks at this monitor from now on.
    pub fn watch(&mut self, name: &str) -> Result<()> {
        self.close();
        let o = self.state.outputs.iter().find(|o| o.about.name == name).ok_or_else(|| anyhow!("there is no monitor {name}"))?;
        let qh = self.queue.handle();
        let source = self.state.sources.create_source(&o.wl, &qh, ());
        let session = self.state.copy.create_session(&source, Options::empty(), &qh, ());
        self.state.look = Some(Look { session, source, size: (0, 0), formats: Vec::new(), device: None, told: false, frame: None });
        self.watching = Some(name.to_owned());
        self.queue.flush()?;
        Ok(())
    }

    /// Looks away: from here on the window manager does nothing for us.
    pub fn close(&mut self) {
        if let Some(l) = self.state.look.take() {
            if let Some(f) = l.frame {
                f.destroy();
            }
            l.session.destroy();
            l.source.destroy();
        }
        self.memory.clear();
        self.newest = None;
        self.watching = None;
        let _ = self.queue.flush();
    }

    pub fn fd(&self) -> std::os::fd::RawFd {
        self.conn.as_fd().as_raw_fd()
    }

    /// The chip the pictures lie on. It exists as soon as the first picture does.
    pub fn gpu(&self) -> Option<&Rc<Gpu>> {
        self.gpu.as_ref().map(|(_, g)| g)
    }

    /// The graphics chip was restarted: everything on it is gone, begin again.
    pub fn forget_gpu(&mut self) {
        self.memory.clear();
        self.newest = None;
        self.gpu = None;
    }

    pub fn picture(&self) -> Option<(&Texture, (u32, u32))> {
        self.newest.map(|i| (&self.memory[i].texture, self.size))
    }

    /// Takes in what the window manager has sent (never waits) and asks for the next picture.
    pub fn work(&mut self) -> Result<Seen> {
        let mut seen = Seen::default();
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e).context("the window manager is gone"),
            }
        }
        self.queue.dispatch_pending(&mut self.state)?;
        let h = std::mem::take(&mut self.state.happened);
        seen.monitors = h.outputs;
        if h.stopped || (h.outputs && self.watching.is_some() && self.monitor().is_none()) {
            self.close();
            seen.other = true;
            return Ok(seen);
        }
        if h.ready {
            self.newest = Some(self.next());
            seen.picture = true;
        }
        if h.failed {
            self.rest = Some(std::time::Instant::now() + std::time::Duration::from_millis(50));
        }
        seen.other |= self.ask()?;
        self.queue.flush()?;
        Ok(seen)
    }

    /// When to come back even if the window manager says nothing.
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.rest
    }

    fn next(&self) -> usize {
        match self.newest {
            Some(i) => 1 - i,
            None => 0,
        }
    }

    /// Asks for the next picture, unless one is on its way. True when the picture has another size than before.
    fn ask(&mut self) -> Result<bool> {
        let mut other = false;
        let Some(look) = &self.state.look else { return Ok(false) };
        if look.frame.is_some() || !look.told || look.size.0 == 0 {
            return Ok(false);
        }
        if let Some(t) = self.rest {
            if std::time::Instant::now() < t {
                return Ok(false);
            }
            self.rest = None;
        }
        if self.memory.is_empty() || self.size != look.size {
            other = self.size != look.size && self.size.0 != 0;
            let (size, device, formats) = (look.size, look.device, look.formats.clone());
            self.prepare(size, device, &formats)?;
        }
        let qh = self.queue.handle();
        let at = self.next();
        let look = self.state.look.as_mut().expect("looked at above");
        let frame = look.session.create_frame(&qh, ());
        frame.attach_buffer(&self.memory[at].wl);
        frame.damage_buffer(0, 0, self.size.0 as i32, self.size.1 as i32);
        frame.capture();
        look.frame = Some(frame);
        Ok(other)
    }

    fn prepare(&mut self, size: (u32, u32), device: Option<u64>, formats: &[(u32, Vec<u64>)]) -> Result<()> {
        self.memory.clear();
        self.newest = None;
        if self.gpu.as_ref().is_none_or(|(d, _)| *d != device) {
            self.gpu = Some((device, Gpu::open(device)?));
        }
        let gpu = self.gpu.as_ref().expect("opened above").1.clone();
        let order = [b"XR24", b"AR24", b"XB24", b"AB24", b"XR30", b"AR30", b"XB30", b"AB30"];
        let qh = self.queue.handle();
        let mut why = anyhow!("the window manager offers no kind of picture we know");
        for want in order {
            let Some((format, modifiers)) = formats.iter().find(|(f, _)| *f == fourcc(want)) else { continue };
            let made = (0..2).map(|_| -> Result<Memory> {
                let buf = gpu.buffer(size.0, size.1, *format, modifiers)?;
                let texture = gpu.texture(&buf)?;
                Ok(Memory { wl: self.state.import(&buf, &qh), texture })
            }).collect::<Result<Vec<_>>>();
            match made {
                Ok(m) => {
                    self.memory = m;
                    self.size = size;
                    return Ok(());
                }
                Err(e) => why = e,
            }
        }
        bail!(why)
    }
}

impl Drop for Eyes {
    fn drop(&mut self) {
        self.close();
    }
}

impl State {
    fn add(&mut self, registry: &WlRegistry, global: u32, version: u32, qh: &QueueHandle<State>) {
        let wl: WlOutput = registry.bind(global, version.min(4), qh, global);
        let xdg = self.xdg.as_ref().map(|m| m.get_xdg_output(&wl, qh, global));
        self.outputs.push(Output { global, wl, xdg, mode: (0, 0), turned: false, about: Monitor::default() });
    }

    fn import(&self, buf: &Dmabuf, qh: &QueueHandle<State>) -> WlBuffer {
        let p = self.dmabuf.create_params(qh, ());
        for (i, plane) in buf.planes.iter().enumerate() {
            p.add(plane.fd.as_fd(), i as u32, plane.offset, plane.pitch, (buf.modifier >> 32) as u32, buf.modifier as u32);
        }
        let b = p.create_immed(buf.width as i32, buf.height as i32, buf.format, zwp_linux_buffer_params_v1::Flags::empty(), qh, ());
        p.destroy();
        b
    }

    fn output(&mut self, global: u32) -> Option<&mut Output> {
        self.outputs.iter_mut().find(|o| o.global == global)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(s: &mut Self, registry: &WlRegistry, e: wl_registry::Event, _: &GlobalListContents, _: &Connection, qh: &QueueHandle<Self>) {
        match e {
            wl_registry::Event::Global { name, interface, version } if interface == WlOutput::interface().name => s.add(registry, name, version, qh),
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(i) = s.outputs.iter().position(|o| o.global == name) {
                    let o = s.outputs.remove(i);
                    if let Some(x) = o.xdg {
                        x.destroy();
                    }
                    if o.wl.version() >= 3 {
                        o.wl.release();
                    }
                    s.happened.outputs = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for State {
    fn event(s: &mut Self, _: &WlOutput, e: wl_output::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(o) = s.output(*global) else { return };
        match e {
            wl_output::Event::Geometry { transform: WEnum::Value(t), .. } => {
                use wl_output::Transform as T;
                o.turned = matches!(t, T::_90 | T::_270 | T::Flipped90 | T::Flipped270);
            }
            wl_output::Event::Mode { flags: WEnum::Value(f), width, height, .. } if f.contains(wl_output::Mode::Current) => o.mode = (width, height),
            wl_output::Event::Name { name } => o.about.name = name,
            wl_output::Event::Description { description } => o.about.description = description,
            wl_output::Event::Done => {
                let (w, h) = if o.turned { (o.mode.1, o.mode.0) } else { o.mode };
                o.about.size = (w.max(0) as u32, h.max(0) as u32);
                s.happened.outputs = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for State {
    fn event(s: &mut Self, _: &ZxdgOutputV1, e: zxdg_output_v1::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(o) = s.output(*global) else { return };
        match e {
            zxdg_output_v1::Event::LogicalPosition { x, y } => o.about.at = (x, y),
            zxdg_output_v1::Event::LogicalSize { width, height } => o.about.logical = (width, height),
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(s: &mut Self, me: &ExtImageCopyCaptureSessionV1, e: ext_image_copy_capture_session_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_image_copy_capture_session_v1::Event as E;
        let Some(l) = s.look.as_mut().filter(|l| l.session == *me) else { return };
        match e {
            E::BufferSize { width, height } => {
                l.begin();
                l.size = (width, height);
            }
            E::DmabufDevice { device } => {
                l.begin();
                l.device = device.get(..8).map(|b| u64::from_ne_bytes(b.try_into().expect("eight bytes")));
            }
            E::DmabufFormat { format, modifiers } => {
                l.begin();
                l.formats.push((format, modifiers.chunks_exact(8).map(|b| u64::from_ne_bytes(b.try_into().expect("eight bytes"))).collect()));
            }
            E::ShmFormat { .. } => l.begin(),
            E::Done => l.told = true,
            E::Stopped => s.happened.stopped = true,
            _ => {}
        }
    }
}

impl Look {
    /// The first word of a new description makes the old one void.
    fn begin(&mut self) {
        if self.told {
            self.told = false;
            self.formats.clear();
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(s: &mut Self, me: &ExtImageCopyCaptureFrameV1, e: ext_image_copy_capture_frame_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use ext_image_copy_capture_frame_v1::Event as E;
        let Some(l) = s.look.as_mut().filter(|l| l.frame.as_ref() == Some(me)) else { return };
        match e {
            E::Ready => {
                l.frame = None;
                me.destroy();
                s.happened.ready = true;
            }
            E::Failed { reason } => {
                l.frame = None;
                me.destroy();
                match reason {
                    WEnum::Value(FailureReason::Stopped) => s.happened.stopped = true,
                    _ => s.happened.failed = true,
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, ()> for State {
    fn event(_: &mut Self, _: &ZwpLinuxBufferParamsV1, _: zwp_linux_buffer_params_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    event_created_child!(State, ZwpLinuxBufferParamsV1, [zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (WlBuffer, ())]);
}

impl Dispatch<ZwpLinuxDmabufV1, ()> for State {
    fn event(_: &mut Self, _: &ZwpLinuxDmabufV1, _: zwp_linux_dmabuf_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);
delegate_noop!(State: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(State: ExtImageCaptureSourceV1);
delegate_noop!(State: ZxdgOutputManagerV1);
