//! Pictures on their way from one copy to another. Never stored.

/// One encoded picture of a shared screen.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    /// H.264 in Annex B form. Key frames carry the parameter sets needed to start decoding at them.
    pub data: Vec<u8>,
    pub key: bool,
    /// When it was captured, in microseconds since the share started.
    pub time_us: u64,
}
