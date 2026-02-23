//! Generic Cap'n Proto pack/unpack helpers using `recapn` with packed encoding.

use anyhow::Result;
use recapn::{
    io,
    io::StreamOptions,
    message::{Message, Reader as MessageReader, ReaderOptions},
    rpc::Empty,
};
use std::io::{BufReader, Cursor};

/// Pack a Cap'n Proto struct into bytes.
///
/// `build` receives a mutable root builder for the schema type `T`.
pub fn pack<T: recapn::ty::Struct>(build: impl FnOnce(T::Builder<'_, Empty>)) -> Result<Vec<u8>> {
    let mut message = Message::global();
    let mut builder = message.builder();
    let root = builder.by_ref().init_struct_root::<T>();
    build(root);
    let mut buf = Vec::new();
    io::write_message_packed(&mut buf, &builder.segments())?;
    Ok(buf)
}

/// Unpack bytes into a value by reading a Cap'n Proto struct.
///
/// `read` receives the root reader for the schema type `T` and returns the result.
pub fn unpack<T: recapn::ty::Struct, R>(
    bytes: &[u8],
    read: impl FnOnce(T::Reader<'_, Empty>) -> Result<R>,
) -> Result<R> {
    let message =
        io::read_from_packed_stream(BufReader::new(Cursor::new(bytes)), StreamOptions::default())?;
    let reader = MessageReader::new(&message, ReaderOptions::default());
    let root = reader.read_as_struct::<T>();
    read(root)
}
