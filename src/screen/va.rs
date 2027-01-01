//! The video part of the graphics chip, reached through VA-API. Small steps of its own instead of a big library:
//! every picture goes out the moment it is done, and we decide picture by picture and place by place how sharp it is.

use super::bits::Bits;
use super::gpu::{Dmabuf, Plane, fourcc};
use crate::library;
use anyhow::{Result, anyhow, bail};
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::ptr::null_mut;
use std::rc::Rc;

type Ptr = *mut c_void;
type Status = c_int;
type Id = c_uint;
const NONE: Id = !0;

library! {
    Lib from ["libva.so.2"] {
        fn vaInitialize(d: Ptr, major: *mut c_int, minor: *mut c_int) -> Status;
        fn vaTerminate(d: Ptr) -> Status;
        fn vaErrorStr(s: Status) -> *const c_char;
        fn vaQueryVendorString(d: Ptr) -> *const c_char;
        fn vaMaxNumEntrypoints(d: Ptr) -> c_int;
        fn vaQueryConfigEntrypoints(d: Ptr, profile: c_int, list: *mut c_int, n: *mut c_int) -> Status;
        fn vaGetConfigAttributes(d: Ptr, profile: c_int, entry: c_int, list: *mut Attrib, n: c_int) -> Status;
        fn vaCreateConfig(d: Ptr, profile: c_int, entry: c_int, list: *mut Attrib, n: c_int, id: *mut Id) -> Status;
        fn vaDestroyConfig(d: Ptr, id: Id) -> Status;
        fn vaCreateSurfaces(d: Ptr, format: c_uint, w: c_uint, h: c_uint, ids: *mut Id, n: c_uint, attribs: *mut c_void, na: c_uint) -> Status;
        fn vaDestroySurfaces(d: Ptr, ids: *mut Id, n: c_int) -> Status;
        fn vaCreateContext(d: Ptr, config: Id, w: c_int, h: c_int, flag: c_int, targets: *mut Id, n: c_int, id: *mut Id) -> Status;
        fn vaDestroyContext(d: Ptr, id: Id) -> Status;
        fn vaCreateBuffer(d: Ptr, ctx: Id, kind: c_int, size: c_uint, n: c_uint, data: *mut c_void, id: *mut Id) -> Status;
        fn vaDestroyBuffer(d: Ptr, id: Id) -> Status;
        fn vaMapBuffer(d: Ptr, id: Id, at: *mut Ptr) -> Status;
        fn vaUnmapBuffer(d: Ptr, id: Id) -> Status;
        fn vaBeginPicture(d: Ptr, ctx: Id, target: Id) -> Status;
        fn vaRenderPicture(d: Ptr, ctx: Id, buffers: *mut Id, n: c_int) -> Status;
        fn vaEndPicture(d: Ptr, ctx: Id) -> Status;
        fn vaSyncSurface(d: Ptr, target: Id) -> Status;
        fn vaExportSurfaceHandle(d: Ptr, id: Id, mem: u32, flags: u32, out: *mut c_void) -> Status;
        fn vaSetErrorCallback(d: Ptr, f: Option<unsafe extern "C" fn(Ptr, *const c_char)>, user: Ptr) -> Ptr;
        fn vaSetInfoCallback(d: Ptr, f: Option<unsafe extern "C" fn(Ptr, *const c_char)>, user: Ptr) -> Ptr;
    }
}
library! { Drm from ["libva-drm.so.2"] { fn vaGetDisplayDRM(fd: c_int) -> Ptr; } }

#[repr(C)]
#[derive(Clone, Copy)]
struct Attrib {
    kind: c_int,
    value: u32,
}

/// One kind of video. Every browser plays H.264; HEVC needs an eighth less for the same picture, but not everybody has it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    /// As browsers call it.
    pub fn name(self) -> &'static str {
        match self {
            Codec::H264 => "avc1.640034",
            Codec::Hevc => "hvc1.1.6.L153.B0",
        }
    }

    pub fn named(name: &str) -> Option<Codec> {
        match name.split('.').next()? {
            "avc1" | "h264" => Some(Codec::H264),
            "hvc1" | "hev1" | "hevc" => Some(Codec::Hevc),
            _ => None,
        }
    }

    /// Can we make it?
    pub fn works(self) -> bool {
        self == Codec::H264
    }

    fn profiles(self) -> &'static [c_int] {
        match self {
            Codec::H264 => &[7, 6, 13],      // High, Main, Constrained Baseline
            Codec::Hevc => &[17],
        }
    }

    /// Side of the squares that can have a sharpness of their own.
    pub fn block(self) -> u32 {
        match self {
            Codec::H264 => 16,
            Codec::Hevc => 64,
        }
    }

    /// How far up or down something may have moved and still be found, in pixels (measured).
    pub fn reach(self) -> i32 {
        match self {
            Codec::H264 => 32,
            Codec::Hevc => 52,
        }
    }

    /// Milliseconds one more step takes, all in all.
    pub fn pace(self) -> f32 {
        6.0
    }
}

/// The connection to the video part of the chip.
pub struct Va {
    lib: &'static Lib,
    display: Ptr,
    pub driver: String,
}

unsafe extern "C" fn quiet(_: Ptr, _: *const c_char) {}

impl Va {
    pub fn open(node: BorrowedFd) -> Result<Rc<Va>> {
        let (lib, drm) = (Lib::get()?, Drm::get()?);
        unsafe {
            let display = (drm.vaGetDisplayDRM)(node.as_raw_fd());
            if display.is_null() {
                bail!("the chip has no video part we could use");
            }
            (lib.vaSetInfoCallback)(display, Some(quiet), null_mut());
            (lib.vaSetErrorCallback)(display, Some(quiet), null_mut());
            let (mut a, mut b) = (0, 0);
            let va = Rc::new(Va { lib, display, driver: String::new() });
            va.ok((lib.vaInitialize)(display, &mut a, &mut b), "starting the video part")?;
            let name = (lib.vaQueryVendorString)(display);
            let driver = if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().into_owned() };
            let mut va = va;
            Rc::get_mut(&mut va).expect("not shared yet").driver = driver;
            Ok(va)
        }
    }

    fn ok(&self, s: Status, what: &str) -> Result<()> {
        if s == 0 {
            return Ok(());
        }
        let why = unsafe { CStr::from_ptr((self.lib.vaErrorStr)(s)) };
        Err(anyhow!("{what}: {}", why.to_string_lossy()))
    }

    /// The profile and way in for this kind of video, if the chip can make it.
    fn way(&self, codec: Codec) -> Option<(c_int, c_int)> {
        for &p in codec.profiles() {
            unsafe {
                let mut list = vec![0; (self.lib.vaMaxNumEntrypoints)(self.display).max(1) as usize];
                let mut n = 0;
                if (self.lib.vaQueryConfigEntrypoints)(self.display, p, list.as_mut_ptr(), &mut n) != 0 {
                    continue;
                }
                for entry in [6, 8] {
                    if list[..n as usize].contains(&entry) {
                        return Some((p, entry));
                    }
                }
            }
        }
        None
    }

    pub fn makes(&self, codec: Codec) -> bool {
        self.way(codec).is_some()
    }

    fn attribute(&self, way: (c_int, c_int), kind: c_int) -> Option<u32> {
        let mut a = Attrib { kind, value: 0x8000_0000 };
        let s = unsafe { (self.lib.vaGetConfigAttributes)(self.display, way.0, way.1, &mut a, 1) };
        (s == 0 && a.value != 0x8000_0000).then_some(a.value)
    }
}

impl Drop for Va {
    fn drop(&mut self) {
        unsafe { (self.lib.vaTerminate)(self.display) };
    }
}

// ---- the structures of VA-API, checked against its headers by their sizes ----

#[repr(C)]
#[derive(Clone, Copy)]
struct PictureH264 {
    id: Id,
    frame_idx: u32,
    flags: u32,
    top: i32,
    bottom: i32,
    pad: [u32; 4],
}

impl PictureH264 {
    const EMPTY: PictureH264 = PictureH264 { id: NONE, frame_idx: 0, flags: 1, top: 0, bottom: 0, pad: [0; 4] };
}

#[repr(C)]
struct SequenceH264 {
    id: u8,
    level: u8,
    intra_period: u32,
    intra_idr_period: u32,
    ip_period: u32,
    bits_per_second: u32,
    max_num_ref_frames: u32,
    width_in_mbs: u16,
    height_in_mbs: u16,
    fields: u32,
    depth_luma: u8,
    depth_chroma: u8,
    refs_in_cycle: u8,
    offset_non_ref: i32,
    offset_top_bottom: i32,
    offset_ref: [i32; 256],
    cropping: u8,
    crop: [u32; 4],
    vui: u8,
    vui_fields: u32,
    aspect: u8,
    sar: [u32; 2],
    tick: u32,
    scale: u32,
    pad: [u32; 4],
}

#[repr(C)]
struct PictureParamH264 {
    now: PictureH264,
    refs: [PictureH264; 16],
    coded: Id,
    pps: u8,
    sps: u8,
    last: u8,
    frame_num: u16,
    init_qp: u8,
    l0_minus1: u8,
    l1_minus1: u8,
    chroma_qp: i8,
    chroma_qp2: i8,
    fields: u32,
    pad: [u32; 4],
}

#[repr(C)]
struct SliceH264 {
    first: u32,
    count: u32,
    info: Id,
    kind: u8,
    pps: u8,
    idr_id: u16,
    poc: u16,
    delta_bottom: i32,
    delta: [i32; 2],
    direct_spatial: u8,
    override_refs: u8,
    l0_minus1: u8,
    l1_minus1: u8,
    l0: [PictureH264; 32],
    l1: [PictureH264; 32],
    luma_denom: u8,
    chroma_denom: u8,
    luma_l0: u8,
    luma_w0: [i16; 32],
    luma_o0: [i16; 32],
    chroma_l0: u8,
    chroma_w0: [[i16; 2]; 32],
    chroma_o0: [[i16; 2]; 32],
    luma_l1: u8,
    luma_w1: [i16; 32],
    luma_o1: [i16; 32],
    chroma_l1: u8,
    chroma_w1: [[i16; 2]; 32],
    chroma_o1: [[i16; 2]; 32],
    cabac_init: u8,
    qp_delta: i8,
    no_deblock: u8,
    alpha: i8,
    beta: i8,
    pad: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PictureHevc {
    id: Id,
    poc: i32,
    flags: u32,
    pad: [u32; 4],
}

impl PictureHevc {
    const EMPTY: PictureHevc = PictureHevc { id: NONE, poc: 0, flags: 1, pad: [0; 4] };
}

#[repr(C)]
struct SequenceHevc {
    profile: u8,
    level: u8,
    tier: u8,
    intra_period: u32,
    intra_idr_period: u32,
    ip_period: u32,
    bits_per_second: u32,
    width: u16,
    height: u16,
    fields: u32,
    min_cb_minus3: u8,
    diff_cb: u8,
    min_tb_minus2: u8,
    diff_tb: u8,
    depth_inter: u8,
    depth_intra: u8,
    pcm: [u32; 4],
    vui: u8,
    vui_fields: u32,
    aspect: u8,
    sar: [u32; 2],
    tick: u32,
    scale: u32,
    min_segmentation: u16,
    max_bytes: u8,
    max_bits: u8,
    scc: u32,
    pad: [u32; 7],
}

#[repr(C)]
struct PictureParamHevc {
    now: PictureHevc,
    refs: [PictureHevc; 15],
    coded: Id,
    collocated: u8,
    last: u8,
    init_qp: u8,
    qp_depth: u8,
    cb: i8,
    cr: i8,
    tile_cols: u8,
    tile_rows: u8,
    col_width: [u8; 19],
    row_height: [u8; 21],
    merge_level: u8,
    ctu_max: u8,
    l0_minus1: u8,
    l1_minus1: u8,
    pps: u8,
    nal: u8,
    fields: u32,
    level_plus1: u8,
    reserved: u8,
    scc: u16,
    pad: [u32; 15],
}

#[repr(C)]
struct SliceHevc {
    first: u32,
    count: u32,
    kind: u8,
    pps: u8,
    l0_minus1: u8,
    l1_minus1: u8,
    l0: [PictureHevc; 15],
    l1: [PictureHevc; 15],
    luma_denom: u8,
    chroma_denom: i8,
    weights: [i8; 180],
    merge_cand: u8,
    qp_delta: i8,
    cb: i8,
    cr: i8,
    beta: i8,
    tc: i8,
    fields: u32,
    weight_at: u32,
    weight_len: u32,
    pad: [u32; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Roi {
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    value: i8,
}

/// The structure begins four bytes into the buffer, so its pointer lies crooked: twelve bytes in.
#[repr(C, packed(4))]
struct RoiParam {
    kind: u32,
    n: u32,
    max: i8,
    min: i8,
    list: *const Roi,
    flags: u32,
    pad: [u32; 5],
}

#[repr(C)]
struct Quality {
    kind: u32,
    level: u32,
    pad: [u32; 4],
}

#[repr(C)]
struct Packed {
    kind: u32,
    bits: u32,
    escaped: u8,
    pad: [u32; 4],
}

#[repr(C)]
struct Segment {
    size: u32,
    bit_offset: u32,
    status: u32,
    reserved: u32,
    data: *const u8,
    next: *const Segment,
    pad: [u32; 4],
}

#[repr(C)]
struct Export {
    fourcc: u32,
    width: u32,
    height: u32,
    objects: u32,
    object: [ExportObject; 4],
    layers: u32,
    layer: [ExportLayer; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ExportObject {
    fd: c_int,
    size: u32,
    modifier: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ExportLayer {
    format: u32,
    planes: u32,
    object: [u32; 4],
    offset: [u32; 4],
    pitch: [u32; 4],
}

const _: () = {
    assert!(size_of::<PictureH264>() == 36);
    assert!(size_of::<SequenceH264>() == 1132);
    assert!(size_of::<PictureParamH264>() == 648);
    assert!(size_of::<SliceH264>() == 3140);
    assert!(size_of::<Roi>() == 10);
    assert!(size_of::<RoiParam>() == 44);       // four bytes of kind in front of the 40 of the structure
    assert!(size_of::<Packed>() == 28);
    assert!(size_of::<Segment>() == 48);
    assert!(size_of::<Export>() == 312);
    assert!(size_of::<PictureHevc>() == 28);
};

/// A rectangle (x, y, width, height) that is drawn `delta` steps coarser, or sharper with a negative number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub delta: i8,
}

/// A finished picture.
pub struct Coded {
    pub data: Vec<u8>,
    pub key: bool,
}

const INIT_QP: u8 = 26;
const SEQUENCE: c_int = 22;
const PICTURE: c_int = 23;
const SLICE: c_int = 24;
const PACKED: c_int = 25;
const PACKED_DATA: c_int = 26;
const MISC: c_int = 27;
const CODED: c_int = 21;

pub struct Encoder {
    va: Rc<Va>,
    pub codec: Codec,
    /// of the screen
    pub size: (u32, u32),
    /// of the video: whole blocks
    full: (u32, u32),
    profile: c_int,
    config: Id,
    context: Id,
    coded: Id,
    input: Id,
    kept: [Id; 2],
    /// Which of the two holds the last picture, and how many pictures ago the last whole one was.
    last: usize,
    count: u32,
    idr: u32,
    regions: usize,
    speed: u32,
}

impl Encoder {
    pub fn new(va: &Rc<Va>, codec: Codec, size: (u32, u32)) -> Result<Encoder> {
        let way = va.way(codec).ok_or_else(|| anyhow!("the graphics chip makes no {codec:?}"))?;
        let block = codec.block();
        let full = (size.0.next_multiple_of(block), size.1.next_multiple_of(16));
        let limit = |kind| va.attribute(way, kind).unwrap_or(4096);
        if size.0 > limit(18) || size.1 > limit(19) {
            bail!("{} x {} is more than the chip's {codec:?} can do", size.0, size.1);
        }
        let lib = va.lib;
        let mut e = Encoder {
            va: va.clone(), codec, size, full, profile: way.0, config: NONE, context: NONE, coded: NONE, input: NONE, kept: [NONE; 2],
            last: 0, count: 0, idr: 0,
            regions: va.attribute(way, 25).map_or(0, |v| (v & 0xff) as usize).min(32),
            speed: va.attribute(way, 21).filter(|v| *v > 1).map_or(0, |v| v),
        };
        unsafe {
            let mut wish = [Attrib { kind: 0, value: 1 }, Attrib { kind: 5, value: 0x10 }, Attrib { kind: 10, value: 0 }];
            let packed = va.attribute(way, 10).unwrap_or(0);
            wish[2].value = packed & 7;
            if packed & 7 != 7 {
                bail!("the chip's {codec:?} writes its own headers only");
            }
            va.ok((lib.vaCreateConfig)(va.display, way.0, way.1, wish.as_mut_ptr(), 3, &mut e.config), "setting up the encoder")?;
            let mut ids = [NONE; 3];
            va.ok((lib.vaCreateSurfaces)(va.display, 1, full.0, full.1, ids.as_mut_ptr(), 3, null_mut(), 0), "memory for the video")?;
            (e.input, e.kept) = (ids[0], [ids[1], ids[2]]);
            va.ok((lib.vaCreateContext)(va.display, e.config, full.0 as c_int, full.1 as c_int, 1, ids.as_mut_ptr(), 3, &mut e.context), "starting the encoder")?;
            // room for the worst picture: about as large as the picture itself
            let room = full.0 * full.1 * 3 / 2 + 65536;
            va.ok((lib.vaCreateBuffer)(va.display, e.context, CODED, room, 1, null_mut(), &mut e.coded), "memory for the finished pictures")?;
        }
        Ok(e)
    }

    /// The picture the encoder reads, as brightness and colour: our program on the chip writes into it.
    pub fn input(&self) -> Result<(Dmabuf, Dmabuf)> {
        unsafe {
            let mut d: Export = zeroed();
            let s = (self.va.lib.vaExportSurfaceHandle)(self.va.display, self.input, 0x4000_0000, 3 | 4, (&raw mut d).cast());
            self.va.ok(s, "the encoder's picture can't be shared")?;
            let fds: Vec<OwnedFd> = (0..d.objects as usize).map(|i| OwnedFd::from_raw_fd(d.object[i].fd)).collect();
            if d.layers != 2 || d.layer[0].planes != 1 || d.layer[1].planes != 1 {
                bail!("the encoder's picture has a layout we don't know");
            }
            let part = |l: &ExportLayer, shift: u32, format: u32| -> Result<Dmabuf> {
                let o = l.object[0] as usize;
                Ok(Dmabuf {
                    width: self.full.0 >> shift, height: self.full.1 >> shift, format, modifier: d.object[o].modifier,
                    planes: vec![Plane { fd: fds[o].try_clone()?, offset: l.offset[0], pitch: l.pitch[0] }],
                })
            };
            Ok((part(&d.layer[0], 0, fourcc(b"R8  "))?, part(&d.layer[1], 1, fourcc(b"GR88"))?))
        }
    }

    /// How many places of a picture can have a sharpness of their own.
    pub fn regions(&self) -> usize {
        self.regions
    }

    fn buffer<T>(&self, list: &mut Vec<Id>, kind: c_int, data: &T) -> Result<()> {
        self.bytes(list, kind, (data as *const T).cast(), size_of::<T>())
    }

    fn bytes(&self, list: &mut Vec<Id>, kind: c_int, data: *const c_void, len: usize) -> Result<()> {
        let mut id = NONE;
        let s = unsafe { (self.va.lib.vaCreateBuffer)(self.va.display, self.context, kind, len as c_uint, 1, data.cast_mut(), &mut id) };
        self.va.ok(s, "a part of the picture")?;
        list.push(id);
        Ok(())
    }

    /// A header written by us: kind 1 = the video, 2 = the picture, 3 = the slice.
    fn header(&self, list: &mut Vec<Id>, kind: u32, (data, bits): (Vec<u8>, usize)) -> Result<()> {
        self.buffer(list, PACKED, &Packed { kind, bits: bits as u32, escaped: 1, pad: [0; 4] })?;
        self.bytes(list, PACKED_DATA, data.as_ptr().cast(), data.len())
    }

    /// Makes the picture that lies in the input. `qp`: 0 is perfect, 51 the coarsest.
    pub fn encode(&mut self, key: bool, qp: u8, regions: &[Region]) -> Result<Coded> {
        let key = key || self.count == 0;
        let count = if key { 0 } else { self.count };
        let next = 1 - self.last;
        let mut list = Vec::with_capacity(12);
        let made = (|| -> Result<Coded> {
            match self.codec {
                Codec::H264 => self.h264(&mut list, key, count, next, qp)?,
                Codec::Hevc => self.hevc(&mut list, key, count, next, qp)?,
            }
            let rois: Vec<Roi> = regions.iter().take(self.regions)
                .map(|r| Roi { x: r.x as i16, y: r.y as i16, w: r.w as u16, h: r.h as u16, value: r.delta }).collect();
            if self.regions > 0 {
                let p = RoiParam { kind: 10, n: rois.len() as u32, max: 51, min: -51, list: rois.as_ptr(), flags: 1, pad: [0; 5] };
                self.buffer(&mut list, MISC, &p)?;
                // the slice has to come last
                let n = list.len();
                list.swap(n - 1, n - 2);
            }
            let lib = self.va.lib;
            unsafe {
                self.va.ok((lib.vaBeginPicture)(self.va.display, self.context, self.input), "beginning a picture")?;
                let r = self.va.ok((lib.vaRenderPicture)(self.va.display, self.context, list.as_mut_ptr(), list.len() as c_int), "describing a picture");
                let e = self.va.ok((lib.vaEndPicture)(self.va.display, self.context), "making a picture");
                r.and(e)?;
                self.va.ok((lib.vaSyncSurface)(self.va.display, self.input), "waiting for a picture")?;
                let mut at = null_mut();
                self.va.ok((lib.vaMapBuffer)(self.va.display, self.coded, &mut at), "fetching a picture")?;
                let mut data = Vec::new();
                let mut bad = false;
                let mut seg: *const Segment = at.cast_const().cast();
                while !seg.is_null() {
                    let s = &*seg;
                    bad |= s.status & 0x8000 != 0;
                    data.extend_from_slice(std::slice::from_raw_parts(s.data, s.size as usize));
                    seg = s.next;
                }
                (lib.vaUnmapBuffer)(self.va.display, self.coded);
                if bad || data.is_empty() {
                    bail!("the encoder gave back nothing");
                }
                Ok(Coded { data, key })
            }
        })();
        for id in list {
            unsafe { (self.va.lib.vaDestroyBuffer)(self.va.display, id) };
        }
        if made.is_ok() {
            self.last = next;
            self.count = count + 1;
            self.idr = self.idr.wrapping_add(key as u32);
        } else {
            self.count = 0;             // begin again with a whole picture
        }
        made
    }

    fn quality(&self, list: &mut Vec<Id>) -> Result<()> {
        let level = std::env::var("RD_LEVEL").ok().and_then(|v| v.parse().ok()).unwrap_or(self.speed);
        if level > 0 {
            self.buffer(list, MISC, &Quality { kind: 6, level, pad: [0; 4] })?;
        }
        Ok(())
    }

    // ---- H.264 ----

    fn sps_h264(&self) -> (Vec<u8>, usize) {
        let (profile, flags) = match self.profile {
            7 => (100, 0),
            6 => (77, 0),
            _ => (66, 0b0100_0000),
        };
        let mut b = Bits::new();
        b.u(8, profile).u(8, flags).u(8, 52).ue(0);
        if profile == 100 {
            b.ue(1).ue(0).ue(0).flag(false).flag(false);
        }
        b.ue(4);                                        // pictures are counted up to 256
        b.ue(2);                                        // shown in the order they come
        b.ue(1).flag(false);                            // one picture to look back at
        b.ue(self.full.0 / 16 - 1).ue(self.full.1 / 16 - 1).flag(true).flag(true);
        let (right, bottom) = (self.full.0 - self.size.0, self.full.1 - self.size.1);
        b.flag(right + bottom > 0);
        if right + bottom > 0 {
            b.ue(0).ue(right / 2).ue(0).ue(bottom / 2);
        }
        b.flag(true);                                   // how to show it
        b.flag(false).flag(false);
        b.flag(true).u(3, 5).flag(false).flag(true).u(8, 1).u(8, 13).u(8, 1);      // the colours of a screen (sRGB), BT.709
        b.flag(true).ue(0).ue(0);
        b.flag(false).flag(false).flag(false).flag(false);
        b.flag(true).flag(true).ue(0).ue(0).ue(15).ue(15).ue(0).ue(1);              // never wait for a later picture
        b.end().unit(&[0x67])
    }

    fn pps_h264(&self) -> (Vec<u8>, usize) {
        let mut b = Bits::new();
        b.ue(0).ue(0).flag(self.profile != 13).flag(false).ue(0).ue(0).ue(0).flag(false).u(2, 0);
        b.se(INIT_QP as i32 - 26).se(0).se(0).flag(true).flag(false).flag(false);
        if self.profile == 7 {
            b.flag(true).flag(false).se(0);
        }
        b.end().unit(&[0x68])
    }

    fn h264(&self, list: &mut Vec<Id>, key: bool, count: u32, next: usize, qp: u8) -> Result<()> {
        let (w, h) = (self.full.0 / 16, self.full.1 / 16);
        let (cabac, big) = (self.profile != 13, self.profile == 7);
        unsafe {
            if key {
                let mut s: SequenceH264 = zeroed();
                (s.level, s.intra_period, s.intra_idr_period, s.ip_period) = (52, 1 << 30, 1 << 30, 1);
                (s.max_num_ref_frames, s.width_in_mbs, s.height_in_mbs) = (1, w as u16, h as u16);
                s.fields = 1 | 1 << 2 | 1 << 5 | 4 << 6 | 2 << 10;
                s.cropping = (self.full != self.size) as u8;
                s.crop = [0, (self.full.0 - self.size.0) / 2, 0, (self.full.1 - self.size.1) / 2];
                self.buffer(list, SEQUENCE, &s)?;
                self.quality(list)?;
                self.header(list, 1, self.sps_h264())?;
                self.header(list, 2, self.pps_h264())?;
            }
            let mut p: PictureParamH264 = zeroed();
            p.now = PictureH264 { id: self.kept[next], frame_idx: count % 256, flags: 8, top: 2 * count as i32, bottom: 2 * count as i32, pad: [0; 4] };
            p.refs = [PictureH264::EMPTY; 16];
            let before = count.wrapping_sub(1);
            let old = PictureH264 { id: self.kept[self.last], frame_idx: before % 256, flags: 8, top: 2 * before as i32, bottom: 2 * before as i32, pad: [0; 4] };
            if !key {
                p.refs[0] = old;
            }
            (p.coded, p.frame_num, p.init_qp) = (self.coded, (count % 256) as u16, INIT_QP);
            p.fields = key as u32 | 1 << 1 | (cabac as u32) << 3 | (big as u32) << 8 | 1 << 9;
            self.buffer(list, PICTURE, &p)?;

            let mut b = Bits::new();
            b.ue(0).ue(if key { 7 } else { 5 }).ue(0).u(8, count % 256);
            if key {
                b.ue(self.idr & 0xff);
            } else {
                b.flag(false).flag(false);
            }
            if key {
                b.flag(false).flag(false);
            } else {
                b.flag(false);
                if cabac {
                    b.ue(0);
                }
            }
            b.se(qp as i32 - INIT_QP as i32).ue(0).se(0).se(0);
            self.header(list, 3, b.unit(&[if key { 0x65 } else { 0x61 }]))?;

            let mut s: SliceH264 = zeroed();
            (s.count, s.info, s.kind) = (w * h, NONE, if key { 2 } else { 0 });
            s.idr_id = (self.idr & 0xff) as u16;
            s.l0 = [PictureH264::EMPTY; 32];
            s.l1 = [PictureH264::EMPTY; 32];
            if !key {
                s.l0[0] = old;
            }
            s.qp_delta = qp as i8 - INIT_QP as i8;
            self.buffer(list, SLICE, &s)
        }
    }

    // ---- HEVC ----

    fn hevc(&self, _list: &mut Vec<Id>, _key: bool, _count: u32, _next: usize, _qp: u8) -> Result<()> {
        bail!("not written yet")
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let (lib, d) = (self.va.lib, self.va.display);
        unsafe {
            if self.coded != NONE {
                (lib.vaDestroyBuffer)(d, self.coded);
            }
            if self.context != NONE {
                (lib.vaDestroyContext)(d, self.context);
            }
            if self.input != NONE {
                let mut ids = [self.input, self.kept[0], self.kept[1]];
                (lib.vaDestroySurfaces)(d, ids.as_mut_ptr(), 3);
            }
            if self.config != NONE {
                (lib.vaDestroyConfig)(d, self.config);
            }
        }
    }
}

