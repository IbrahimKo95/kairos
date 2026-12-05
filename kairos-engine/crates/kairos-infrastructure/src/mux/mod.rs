//! Écriture des clips et des parties entières en MP4, sans réencodage (simple réemballage des
//! paquets).

pub mod annexb;
mod mp4_stream;
mod mp4_writer;

pub use mp4_stream::Mp4StreamMuxer;
pub use mp4_writer::Mp4ClipMuxer;
