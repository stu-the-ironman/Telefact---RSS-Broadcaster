use crate::frame::Frame;

/// Context passed to post-processing stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostProcessContext {
    pub frame_index: u64,
    pub fps: u32,
}

/// Optional post-processing stage (e.g. future scanlines, CRT or static
/// effects). The default renderer has no stages attached and produces clean
/// Teletext output.
pub trait PostProcess: Send + Sync {
    fn process(&self, frame: &mut Frame, context: &PostProcessContext);
}
