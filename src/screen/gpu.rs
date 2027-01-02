//! The graphics chip: buffers the window manager can copy the screen into, and the small program that runs on the chip,
//! compares the new picture with what the browser already has, and turns what changed into the colours a video needs.

use super::plan::Area;
use crate::library;
use anyhow::{Context as _, Result, anyhow, bail};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr::{null, null_mut};
use std::rc::Rc;

type Ptr = *mut c_void;

library! {
    Gbm from ["libgbm.so.1"] {
        fn gbm_create_device(fd: c_int) -> Ptr;
        fn gbm_device_destroy(dev: Ptr);
        fn gbm_bo_create_with_modifiers2(dev: Ptr, w: u32, h: u32, format: u32, modifiers: *const u64, count: c_uint, flags: u32) -> Ptr;
        fn gbm_bo_create(dev: Ptr, w: u32, h: u32, format: u32, flags: u32) -> Ptr;
        fn gbm_bo_get_plane_count(bo: Ptr) -> c_int;
        fn gbm_bo_get_fd_for_plane(bo: Ptr, plane: c_int) -> c_int;
        fn gbm_bo_get_stride_for_plane(bo: Ptr, plane: c_int) -> u32;
        fn gbm_bo_get_offset(bo: Ptr, plane: c_int) -> u32;
        fn gbm_bo_get_modifier(bo: Ptr) -> u64;
        fn gbm_bo_destroy(bo: Ptr);
    }
}

library! {
    Egl from ["libEGL.so.1"] {
        fn eglGetPlatformDisplay(platform: c_uint, native: Ptr, attribs: *const isize) -> Ptr;
        fn eglInitialize(dpy: Ptr, major: *mut c_int, minor: *mut c_int) -> c_uint;
        fn eglTerminate(dpy: Ptr) -> c_uint;
        fn eglBindAPI(api: c_uint) -> c_uint;
        fn eglCreateContext(dpy: Ptr, config: Ptr, share: Ptr, attribs: *const c_int) -> Ptr;
        fn eglDestroyContext(dpy: Ptr, ctx: Ptr) -> c_uint;
        fn eglMakeCurrent(dpy: Ptr, draw: Ptr, read: Ptr, ctx: Ptr) -> c_uint;
        fn eglGetProcAddress(name: *const c_char) -> Ptr;
        fn eglCreateImage(dpy: Ptr, ctx: Ptr, target: c_uint, buffer: Ptr, attribs: *const isize) -> Ptr;
        fn eglDestroyImage(dpy: Ptr, image: Ptr) -> c_uint;
        fn eglGetError() -> c_int;
    }
}

macro_rules! gl_functions {
    ($(fn $f:ident($($t:ty),*) $(-> $r:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Calls { $($f: unsafe extern "C" fn($($t),*) $(-> $r)?),* }
        impl Calls {
            fn load(egl: &Egl) -> Result<Calls> {
                Ok(Calls { $($f: {
                    let name = CString::new(stringify!($f))?;
                    let p = unsafe { (egl.eglGetProcAddress)(name.as_ptr()) };
                    if p.is_null() { bail!("the graphics driver has no {}", stringify!($f)); }
                    #[allow(clippy::missing_transmute_annotations)]
                    unsafe { std::mem::transmute(p) }
                }),* })
            }
        }
    };
}

gl_functions! {
    fn glCreateShader(c_uint) -> c_uint;
    fn glShaderSource(c_uint, c_int, *const *const c_char, *const c_int);
    fn glCompileShader(c_uint);
    fn glGetShaderiv(c_uint, c_uint, *mut c_int);
    fn glGetShaderInfoLog(c_uint, c_int, *mut c_int, *mut c_char);
    fn glDeleteShader(c_uint);
    fn glCreateProgram() -> c_uint;
    fn glAttachShader(c_uint, c_uint);
    fn glLinkProgram(c_uint);
    fn glGetProgramiv(c_uint, c_uint, *mut c_int);
    fn glGetProgramInfoLog(c_uint, c_int, *mut c_int, *mut c_char);
    fn glUseProgram(c_uint);
    fn glUniform2i(c_int, c_int, c_int);
    fn glUniform1i(c_int, c_int);
    fn glUniform1iv(c_int, c_int, *const c_int);
    fn glUniform4i(c_int, c_int, c_int, c_int, c_int);
    fn glTexStorage2D(c_uint, c_int, c_uint, c_int, c_int);
    fn glGenTextures(c_int, *mut c_uint);
    fn glDeleteTextures(c_int, *const c_uint);
    fn glBindTexture(c_uint, c_uint);
    fn glActiveTexture(c_uint);
    fn glTexParameteri(c_uint, c_uint, c_int);
    fn glBindImageTexture(c_uint, c_uint, c_int, u8, c_int, c_uint, c_uint);
    fn glGenBuffers(c_int, *mut c_uint);
    fn glDeleteBuffers(c_int, *const c_uint);
    fn glBindBuffer(c_uint, c_uint);
    fn glBindBufferBase(c_uint, c_uint, c_uint);
    fn glBufferStorage(c_uint, isize, *const c_void, c_uint);
    fn glMapBufferRange(c_uint, isize, isize, c_uint) -> Ptr;
    fn glDispatchCompute(c_uint, c_uint, c_uint);
    fn glMemoryBarrier(c_uint);
    fn glFenceSync(c_uint, c_uint) -> Ptr;
    fn glClientWaitSync(Ptr, c_uint, u64) -> c_uint;
    fn glDeleteSync(Ptr);
    fn glPixelStorei(c_uint, c_int);
    fn glGetTextureSubImage(c_uint, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_uint, c_uint, c_int, Ptr);
    fn glGetError() -> c_uint;
    fn glGetGraphicsResetStatus() -> c_uint;
    fn glEGLImageTargetTexStorageEXT(c_uint, Ptr, *const c_int);
}

const TEXTURE_2D: c_uint = 0x0DE1;
const SSBO: c_uint = 0x90D2;

/// A picture in the chip's memory that can be handed from one program to another.
pub struct Dmabuf {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub modifier: u64,
    pub planes: Vec<Plane>,
}

pub struct Plane {
    pub fd: OwnedFd,
    pub offset: u32,
    pub pitch: u32,
}

pub const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

/// Our own place on the graphics chip. It belongs to the thread that made it.
pub struct Gpu {
    egl: &'static Egl,
    gbm: &'static Gbm,
    gl: Calls,
    display: Ptr,
    context: Ptr,
    device: Ptr,
    pub node: OwnedFd,
    /// our programs on the chip
    scan: c_uint,
    rows: c_uint,
    fits: c_uint,
    relay: c_uint,
}

impl Gpu {
    /// `device`: the number of the chip the window manager draws with, if it said so.
    pub fn open(device: Option<u64>) -> Result<Rc<Gpu>> {
        let node = render_node(device)?;
        let (gbm, egl) = (Gbm::get()?, Egl::get()?);
        unsafe {
            let dev = (gbm.gbm_create_device)(node.as_raw_fd());
            if dev.is_null() {
                bail!("the graphics chip gives us no buffers");
            }
            let display = (egl.eglGetPlatformDisplay)(0x31D7, dev, null());
            let (mut a, mut b) = (0, 0);
            if display.is_null() || (egl.eglInitialize)(display, &mut a, &mut b) == 0 {
                bail!("no way to the graphics chip (EGL {:#x})", (egl.eglGetError)());
            }
            (egl.eglBindAPI)(0x30A2);
            // told when the chip had to be restarted, instead of reading nonsense
            let wish = [0x3098, 4, 0x30FB, 5, 0x30FD, 1, 0x31BD, 0x31BF, 0x3038];
            let plain = [0x3098, 4, 0x30FB, 5, 0x30FD, 1, 0x3038];
            let mut context = (egl.eglCreateContext)(display, null_mut(), null_mut(), wish.as_ptr());
            if context.is_null() {
                context = (egl.eglCreateContext)(display, null_mut(), null_mut(), plain.as_ptr());
            }
            if context.is_null() || (egl.eglMakeCurrent)(display, null_mut(), null_mut(), context) == 0 {
                bail!("the graphics driver is too old (EGL {:#x}, OpenGL 4.5 is needed)", (egl.eglGetError)());
            }
            let gl = Calls::load(egl)?;
            let mut gpu = Gpu { egl, gbm, gl, display, context, device: dev, node, scan: 0, rows: 0, fits: 0, relay: 0 };
            gpu.scan = gpu.program(include_str!("scan.glsl"))?;
            gpu.rows = gpu.program(include_str!("rows.glsl"))?;
            gpu.fits = gpu.program(include_str!("match.glsl"))?;
            gpu.relay = gpu.program(include_str!("relay.glsl"))?;
            Ok(Rc::new(gpu))
        }
    }

    unsafe fn program(&self, source: &str) -> Result<c_uint> {
        unsafe {
            let gl = &self.gl;
            let text = CString::new(format!("#version 450 core\n{}\n{source}", include_str!("colour.glsl")))?;
            let shader = (gl.glCreateShader)(0x91B9);
            (gl.glShaderSource)(shader, 1, &text.as_ptr(), null());
            (gl.glCompileShader)(shader);
            let mut ok = 0;
            (gl.glGetShaderiv)(shader, 0x8B81, &mut ok);
            let mut log = vec![0u8; 4096];
            if ok == 0 {
                (gl.glGetShaderInfoLog)(shader, 4096, null_mut(), log.as_mut_ptr().cast());
                bail!("the program for the graphics chip does not compile: {}", CStr::from_ptr(log.as_ptr().cast()).to_string_lossy());
            }
            let program = (gl.glCreateProgram)();
            (gl.glAttachShader)(program, shader);
            (gl.glLinkProgram)(program);
            (gl.glDeleteShader)(shader);
            (gl.glGetProgramiv)(program, 0x8B82, &mut ok);
            if ok == 0 {
                (gl.glGetProgramInfoLog)(program, 4096, null_mut(), log.as_mut_ptr().cast());
                bail!("the program for the graphics chip does not link: {}", CStr::from_ptr(log.as_ptr().cast()).to_string_lossy());
            }
            Ok(program)
        }
    }

    /// A buffer in one of these layouts, the one the chip likes best.
    pub fn buffer(&self, width: u32, height: u32, format: u32, modifiers: &[u64]) -> Result<Dmabuf> {
        const INVALID: u64 = 0x00ff_ffff_ffff_ffff;
        let gbm = self.gbm;
        unsafe {
            let known: Vec<u64> = modifiers.iter().copied().filter(|m| *m != INVALID).collect();
            let bo = if known.is_empty() {
                (gbm.gbm_bo_create)(self.device, width, height, format, 4)
            } else {
                (gbm.gbm_bo_create_with_modifiers2)(self.device, width, height, format, known.as_ptr(), known.len() as c_uint, 4)
            };
            if bo.is_null() {
                bail!("no memory for a picture of {width} x {height}");
            }
            let count = (gbm.gbm_bo_get_plane_count)(bo);
            let mut planes = Vec::new();
            for i in 0..count {
                let fd = (gbm.gbm_bo_get_fd_for_plane)(bo, i);
                if fd < 0 {
                    break;
                }
                planes.push(Plane { fd: OwnedFd::from_raw_fd(fd), offset: (gbm.gbm_bo_get_offset)(bo, i), pitch: (gbm.gbm_bo_get_stride_for_plane)(bo, i) });
            }
            let modifier = if known.is_empty() { INVALID } else { (gbm.gbm_bo_get_modifier)(bo) };
            (gbm.gbm_bo_destroy)(bo);           // the memory lives as long as its descriptors
            if planes.len() != count.max(1) as usize {
                bail!("the graphics chip does not hand out its buffers");
            }
            Ok(Dmabuf { width, height, format, modifier, planes })
        }
    }

    /// The same picture as something our programs on the chip can read and write.
    pub fn texture(self: &Rc<Self>, buf: &Dmabuf) -> Result<Texture> {
        const INVALID: u64 = 0x00ff_ffff_ffff_ffff;
        let mut a: Vec<isize> = vec![0x3057, buf.width as isize, 0x3056, buf.height as isize, 0x3271, buf.format as isize, 0x30D2, 1];
        for (i, p) in buf.planes.iter().enumerate().take(4) {
            let base = if i < 3 { 0x3272 + 3 * i as isize } else { 0x3440 };
            a.extend([base, p.fd.as_raw_fd() as isize, base + 1, p.offset as isize, base + 2, p.pitch as isize]);
            if buf.modifier != INVALID {
                let m = 0x3443 + 2 * i as isize;
                a.extend([m, (buf.modifier & 0xffff_ffff) as isize, m + 1, (buf.modifier >> 32) as isize]);
            }
        }
        a.push(0x3038);
        unsafe {
            let image = (self.egl.eglCreateImage)(self.display, null_mut(), 0x3270, null_mut(), a.as_ptr());
            if image.is_null() {
                bail!("the chip can't read a picture ({} x {}, {:?}, layout {:#x}): EGL {:#x}", buf.width, buf.height,
                      buf.format.to_le_bytes().map(char::from), buf.modifier, (self.egl.eglGetError)());
            }
            let gl = &self.gl;
            while (gl.glGetError)() != 0 {}
            let mut id = 0;
            (gl.glGenTextures)(1, &mut id);
            (gl.glBindTexture)(TEXTURE_2D, id);
            (gl.glEGLImageTargetTexStorageEXT)(TEXTURE_2D, image, null());
            for (k, v) in [(0x2801, 0x2600), (0x2800, 0x2600), (0x2802, 0x812F), (0x2803, 0x812F)] {
                (gl.glTexParameteri)(TEXTURE_2D, k, v);
            }
            (gl.glBindTexture)(TEXTURE_2D, 0);
            (self.egl.eglDestroyImage)(self.display, image);
            let e = (gl.glGetError)();
            if e != 0 {
                (gl.glDeleteTextures)(1, &id);
                bail!("the chip can't use a picture (OpenGL {e:#x})");
            }
            Ok(Texture { gpu: self.clone(), id })
        }
    }

    /// A picture only our programs use: brightness (one byte) or colour (two).
    fn scratch(self: &Rc<Self>, width: u32, height: u32, kind: c_uint) -> Result<Texture> {
        let gl = &self.gl;
        unsafe {
            while (gl.glGetError)() != 0 {}
            let mut id = 0;
            (gl.glGenTextures)(1, &mut id);
            (gl.glBindTexture)(TEXTURE_2D, id);
            (gl.glTexStorage2D)(TEXTURE_2D, 1, kind, width as c_int, height as c_int);
            (gl.glBindTexture)(TEXTURE_2D, 0);
            let t = Texture { gpu: self.clone(), id };
            match (gl.glGetError)() {
                0 => Ok(t),
                e => bail!("no memory on the graphics chip (OpenGL {e:#x})"),
            }
        }
    }

    /// The chip had to be restarted (another program crashed it): everything of ours on it is gone.
    pub fn lost(&self) -> bool {
        unsafe { (self.gl.glGetGraphicsResetStatus)() != 0 }
    }

    /// Waits until the chip has done everything asked so far.
    fn finish(&self) -> Result<()> {
        unsafe {
            let fence = (self.gl.glFenceSync)(0x9117, 0);
            let r = (self.gl.glClientWaitSync)(fence, 1, 2_000_000_000);
            (self.gl.glDeleteSync)(fence);
            match r {
                0x911A | 0x911C => Ok(()),
                _ => Err(anyhow!("the graphics chip does not answer")),
            }
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            (self.egl.eglMakeCurrent)(self.display, null_mut(), null_mut(), null_mut());
            (self.egl.eglDestroyContext)(self.display, self.context);
            (self.egl.eglTerminate)(self.display);
            (self.gbm.gbm_device_destroy)(self.device);
        }
    }
}

pub struct Texture {
    gpu: Rc<Gpu>,
    id: c_uint,
}

impl Drop for Texture {
    fn drop(&mut self) {
        unsafe { (self.gpu.gl.glDeleteTextures)(1, &self.id) }
    }
}

/// Memory both sides see: the program on the chip and we.
struct Shared {
    gpu: Rc<Gpu>,
    id: c_uint,
    at: *mut u32,
    len: usize,
}

impl Shared {
    fn new(gpu: &Rc<Gpu>, len: usize, read: bool) -> Result<Shared> {
        unsafe {
            let gl = &gpu.gl;
            let mut id = 0;
            (gl.glGenBuffers)(1, &mut id);
            (gl.glBindBuffer)(SSBO, id);
            let access = 0x40 | 0x80 | if read { 1 } else { 2 };
            (gl.glBufferStorage)(SSBO, (len * 4) as isize, null(), access | if read { 0x200 } else { 0 });
            let at = (gl.glMapBufferRange)(SSBO, 0, (len * 4) as isize, access).cast::<u32>();
            if at.is_null() {
                (gl.glDeleteBuffers)(1, &id);
                bail!("no shared memory with the graphics chip");
            }
            Ok(Shared { gpu: gpu.clone(), id, at, len })
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { (self.gpu.gl.glDeleteBuffers)(1, &self.id) }
    }
}

/// Side of a tile in pixels: what changed is found and sent in tiles of this size.
pub const TILE: u32 = 32;

/// What the chip says about a tile.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Found(u32);

impl Found {
    pub fn new(changed: bool, detail: u32) -> Found {
        Found((changed as u32) << 31 | detail & 0x7fff_ffff)
    }
    /// It looks different from what the video has.
    pub fn changed(self) -> bool {
        self.0 >> 31 != 0
    }
    /// How much there is to draw: the sum of the steps from pixel to pixel. Text is a lot, an empty area nothing.
    pub fn detail(self) -> u32 {
        self.0 & 0x7fff_ffff
    }
}

/// The most columns of tiles that are asked how far a page moved.
pub const WITNESSES: usize = 16;

/// Compares the screen with the picture the encoder holds and brings over what is allowed to come.
pub struct Scanner {
    gpu: Rc<Gpu>,
    allow: Shared,
    found: Shared,
    rows: Shared,
    misses: Shared,
    /// what the encoder's picture held before the last look, where something changed
    old: (Texture, Texture),
    size: (u32, u32),
    pub across: u32,
    pub down: u32,
    /// colours for plain pictures, not for a video
    still: bool,
}

const R8: c_uint = 0x8229;
const RG8: c_uint = 0x822B;

impl Scanner {
    /// `size`: of the screen; the picture of the encoder may be a little larger.
    pub fn new(gpu: &Rc<Gpu>, size: (u32, u32), still: bool) -> Result<Scanner> {
        let (across, down) = (size.0.div_ceil(TILE), size.1.div_ceil(TILE));
        let n = (across * down) as usize;
        let (w, h) = (across * TILE, down * TILE);
        let s = Scanner {
            gpu: gpu.clone(), allow: Shared::new(gpu, n.div_ceil(32), false)?, found: Shared::new(gpu, n, true)?,
            rows: Shared::new(gpu, WITNESSES * size.1 as usize * 2, true)?, misses: Shared::new(gpu, n * 4, true)?,
            old: (gpu.scratch(w, h, R8)?, gpu.scratch(w / 2, h / 2, RG8)?), size, across, down, still,
        };
        s.allow_all();
        Ok(s)
    }

    pub fn allow_all(&self) {
        unsafe { std::slice::from_raw_parts_mut(self.allow.at, self.allow.len) }.fill(!0);
    }

    /// Only these tiles may come over now, the others are reported as changed and wait.
    pub fn allow(&self, tiles: impl Iterator<Item = bool>) {
        let words = unsafe { std::slice::from_raw_parts_mut(self.allow.at, self.allow.len) };
        let mut word = 0;
        let mut n = 0;
        for yes in tiles {
            word |= (yes as u32) << (n % 32);
            n += 1;
            if n % 32 == 0 {
                words[n / 32 - 1] = word;
                word = 0;
            }
        }
        if n % 32 != 0 {
            words[n / 32] = word;
        }
    }

    /// Everything the programs read and write, in the places they expect it.
    unsafe fn bind(&self, program: c_uint, screen: Option<&Texture>, luma: &Texture, chroma: &Texture) {
        let gl = &self.gpu.gl;
        unsafe {
            (gl.glUseProgram)(program);
            if let Some(s) = screen {
                (gl.glActiveTexture)(0x84C0);
                (gl.glBindTexture)(TEXTURE_2D, s.id);
            }
            for (i, (t, kind)) in [(luma, R8), (chroma, RG8), (&self.old.0, R8), (&self.old.1, RG8)].into_iter().enumerate() {
                (gl.glBindImageTexture)(i as c_uint, t.id, 0, 0, 0, 0x88BA, kind);
            }
            (gl.glUniform2i)(0, self.size.0 as c_int, self.size.1 as c_int);
            (gl.glUniform1i)(1, self.across as c_int);
            (gl.glUniform1i)(20, self.still as c_int);
        }
    }

    fn run(&self, buffers: [&Shared; 3], groups: (u32, u32)) -> Result<()> {
        let gl = &self.gpu.gl;
        unsafe {
            for (i, b) in buffers.iter().enumerate() {
                (gl.glBindBufferBase)(SSBO, i as c_uint, b.id);
            }
            (gl.glDispatchCompute)(groups.0, groups.1, 1);
            (gl.glMemoryBarrier)(0x4000 | 0x20 | 0x2000 | 0x8);
        }
        self.gpu.finish()?;
        match unsafe { (gl.glGetError)() } {
            0 => Ok(()),
            e => bail!("a program on the graphics chip failed (OpenGL {e:#x})"),
        }
    }

    pub fn scan(&self, screen: &Texture, luma: &Texture, chroma: &Texture) -> Result<&[Found]> {
        unsafe { self.bind(self.gpu.scan, Some(screen), luma, chroma) };
        self.run([&self.allow, &self.found, &self.rows], (self.across, self.down))?;
        Ok(unsafe { std::slice::from_raw_parts(self.found.at.cast::<Found>(), self.found.len) })
    }

    /// The rows of these columns of tiles as numbers, before and after the last look: (old, new) for each column.
    pub fn strips(&self, luma: &Texture, chroma: &Texture, columns: &[u32]) -> Result<Vec<(Vec<u32>, Vec<u32>)>> {
        let list: Vec<c_int> = columns.iter().take(WITNESSES).map(|c| *c as c_int).collect();
        let high = self.size.1 as usize;
        unsafe {
            self.bind(self.gpu.rows, None, luma, chroma);
            (self.gpu.gl.glUniform1iv)(2, list.len() as c_int, list.as_ptr());
        }
        self.run([&self.allow, &self.found, &self.rows], (list.len() as u32, self.size.1.div_ceil(64)))?;
        let all = unsafe { std::slice::from_raw_parts(self.rows.at, self.rows.len) };
        Ok(all.chunks_exact(2 * high).take(list.len()).map(|c| c.chunks_exact(2).map(|p| (p[0], p[1])).unzip()).collect())
    }

    /// For every square of 16 pixels: how many of them are not what they should be if everything had moved by this much.
    pub fn misses(&self, luma: &Texture, chroma: &Texture, by: (i32, i32)) -> Result<(&[u32], usize, usize)> {
        unsafe {
            self.bind(self.gpu.fits, None, luma, chroma);
            (self.gpu.gl.glUniform2i)(2, by.0, by.1);
        }
        let (w, h) = (self.across * 2, self.size.1.div_ceil(16));
        self.run([&self.allow, &self.found, &self.misses], (w, h))?;
        Ok((unsafe { std::slice::from_raw_parts(self.misses.at, (w * h) as usize) }, w as usize, h as usize))
    }

    /// Lets the encoder's picture show the page on its way: the area has moved by `part` rows (an even number) of `whole`.
    /// The next look at the screen puts everything right again.
    pub fn relay(&self, screen: &Texture, luma: &Texture, chroma: &Texture, area: Area, part: i32, whole: i32) -> Result<()> {
        unsafe {
            self.bind(self.gpu.relay, Some(screen), luma, chroma);
            let gl = &self.gpu.gl;
            (gl.glUniform4i)(2, area.l as c_int, area.t as c_int, area.r.min(self.size.0) as c_int, area.b.min(self.size.1) as c_int);
            (gl.glUniform1i)(3, part);
            (gl.glUniform1i)(4, whole);
        }
        self.run([&self.allow, &self.found, &self.rows], ((area.r - area.l).div_ceil(16), (area.b - area.t).div_ceil(16)))
    }
}

/// The picture as plain pictures are made of it, in memory the processor reads quickly.
pub struct Mirror {
    gpu: Rc<Gpu>,
    at: Shared,
    w: usize,
    h: usize,
}

impl Mirror {
    /// With the two textures to look at the screen with.
    pub fn new(gpu: &Rc<Gpu>, size: (u32, u32)) -> Result<(Mirror, Texture, Texture)> {
        let (w, h) = (size.0.next_multiple_of(TILE), size.1.next_multiple_of(TILE));
        let at = Shared::new(gpu, (w * h * 3 / 8) as usize, true)?;
        Ok((Mirror { gpu: gpu.clone(), at, w: w as usize, h: h as usize }, gpu.scratch(w, h, R8)?, gpu.scratch(w / 2, h / 2, RG8)?))
    }

    /// Brings these places up to date.
    pub fn fetch(&self, luma: &Texture, chroma: &Texture, areas: &[Area]) -> Result<()> {
        let gl = &self.gpu.gl;
        unsafe {
            (gl.glMemoryBarrier)(0x100 | 0x80);
            (gl.glBindBuffer)(0x88EB, self.at.id);
            (gl.glPixelStorei)(0x0D05, 1);
            // (the two parts of the colour stay side by side: read on their own, this driver gives the first one twice)
            for (t, kind, half, from) in [(luma, 0x1903, 1, 0), (chroma, 0x8227, 2, self.w * self.h)] {
                (gl.glPixelStorei)(0x0D02, (self.w / half) as c_int);
                for a in areas {
                    let [l, t_, r, b] = [a.l, a.t, a.r, a.b].map(|v| v as usize / half);
                    let to = from + t_ * self.w + l * half;
                    (gl.glGetTextureSubImage)(t.id, 0, l as c_int, t_ as c_int, 0, (r - l) as c_int, (b - t_) as c_int, 1, kind, 0x1401, (self.at.len * 4 - to) as c_int, to as Ptr);
                }
            }
            (gl.glPixelStorei)(0x0D02, 0);
            (gl.glBindBuffer)(0x88EB, 0);
            (gl.glMemoryBarrier)(0x4000);
            self.gpu.finish()?;
            match (gl.glGetError)() {
                0 => Ok(()),
                e => bail!("the picture could not be read back (OpenGL {e:#x})"),
            }
        }
    }

    /// Where this place begins in both parts of the picture: brightness, one byte for each pixel, and colour, two bytes for
    /// every square of four. How long a row is, is the same for both.
    pub fn place(&self, x: u32, y: u32) -> (&[u8], &[u8], usize) {
        let all = unsafe { std::slice::from_raw_parts(self.at.at.cast::<u8>(), self.at.len * 4) };
        let (x, y, n) = (x as usize, y as usize, self.w * self.h);
        (&all[y * self.w + x..n], &all[n + y / 2 * self.w + x..n * 3 / 2], self.w)
    }
}

/// The door to the graphics chip, without the right to change what the monitors show.
fn render_node(device: Option<u64>) -> Result<OwnedFd> {
    use std::os::unix::fs::MetadataExt;
    let mut nodes: Vec<_> = std::fs::read_dir("/dev/dri").context("this computer has no graphics chip we could use")?
        .flatten().filter(|e| e.file_name().to_string_lossy().starts_with("renderD")).map(|e| e.path()).collect();
    nodes.sort();
    // the window manager names its chip by the card's or by the render node's number; both belong to the same device
    let same = |p: &std::path::Path| -> bool {
        let Some(want) = device else { return true };
        let Ok(m) = std::fs::metadata(p) else { return false };
        if m.rdev() == want {
            return true;
        }
        let home = |d: u64| std::fs::canonicalize(format!("/sys/dev/char/{}:{}/device", libc::major(d), libc::minor(d))).ok();
        home(m.rdev()).is_some() && home(m.rdev()) == home(want)
    };
    let path = nodes.iter().find(|p| same(p)).or(nodes.first()).ok_or_else(|| anyhow!("this computer has no graphics chip we could use"))?;
    Ok(std::fs::File::options().read(true).write(true).open(path).with_context(|| format!("{}", path.display()))?.into())
}
