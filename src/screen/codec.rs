/// How pictures travel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Codec {
    /// Plain pictures of every place that changed. Every browser can show them, every computer can make them, but they
    /// need several times as many bytes: only where a video is not possible.
    Jpeg,
    /// The video every browser plays and nearly every graphics chip makes. (HEVC and AV1 would need a sixth less for the
    /// same picture, measured; not everybody has them.)
    H264,
}

impl Codec {
    /// As browsers call it.
    pub fn name(self) -> &'static str {
        match self {
            Codec::Jpeg => "jpeg",
            Codec::H264 => "avc1.640034",
        }
    }

    pub fn named(name: &str) -> Option<Codec> {
        match name.split('.').next()? {
            "jpeg" => Some(Codec::Jpeg),
            "avc1" | "h264" => Some(Codec::H264),
            _ => None,
        }
    }

    /// Side of the squares that can have a sharpness of their own.
    pub fn block(self) -> u32 {
        match self {
            Codec::Jpeg => 32,
            Codec::H264 => 16,
        }
    }

    /// How far up or down something may have moved and still be found, in pixels (measured). 0: it is never looked for.
    pub fn reach(self) -> i32 {
        match self {
            Codec::Jpeg => 0,
            Codec::H264 => 32,
        }
    }

    /// Milliseconds one more step takes, all in all.
    pub fn pace(self) -> f32 {
        6.0
    }
}
