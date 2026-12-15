//! Messages on a stream: one JSON value per line, with a size limit.
//!
//! The limit is not about the peer being hostile (it is the same user, and is
//! checked to be). A bug on either side that writes without ever ending a line
//! should be an error, and not the daemon quietly growing without bound.

use std::io::{self, BufRead, Write};

use serde::{Serialize, de::DeserializeOwned};

/// The most one message may be. A frame of fifty cards is tens of kilobytes.
pub const LARGEST: usize = 8 * 1024 * 1024;

pub fn write<T: Serialize>(to: &mut impl Write, message: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    // One `write_all`, so that two threads sharing a stream behind a lock never
    // interleave half a line each.
    to.write_all(&line)?;
    to.flush()
}

/// The next message, or `None` where the stream ended cleanly between two.
pub fn read<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    read_limited(from, LARGEST)
}

pub(crate) fn read_limited<T: DeserializeOwned>(
    from: &mut impl BufRead,
    limit: usize,
) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    loop {
        let buffer = from.fill_buf()?;
        if buffer.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the stream ended in the middle of a message",
                ))
            };
        }
        let (take, found) = match buffer.iter().position(|byte| *byte == b'\n') {
            Some(end) => (end + 1, true),
            None => (buffer.len(), false),
        };
        // A launcher Hello can contain a large inherited environment. Only
        // that envelope gets the legacy allowance during negotiation.
        let bound = if limit == 0 {
            let legacy = b"{\"Hello\":";
            if line
                .iter()
                .chain(&buffer[..take])
                .take(legacy.len())
                .copied()
                .eq(legacy.iter().copied())
            {
                LARGEST
            } else {
                crate::surface::LIMIT
            }
        } else {
            limit
        };
        if line.len() + take > bound {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a message is larger than a message may be",
            ));
        }
        line.extend_from_slice(&buffer[..take]);
        from.consume(take);
        if found {
            line.pop();
            return serde_json::from_slice(&line)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Reply, Request};
    use std::io::Cursor;

    #[test]
    fn messages_follow_one_another_and_the_stream_ends_cleanly() {
        let mut bytes = Vec::new();
        write(&mut bytes, &Request::Render).unwrap();
        write(&mut bytes, &Reply::Changed).unwrap();
        let mut from = Cursor::new(bytes);
        assert_eq!(read::<Request>(&mut from).unwrap(), Some(Request::Render));
        assert_eq!(read::<Reply>(&mut from).unwrap(), Some(Reply::Changed));
        assert_eq!(read::<Reply>(&mut from).unwrap(), None);
    }

    #[test]
    fn a_stream_cut_in_the_middle_of_a_message_is_an_error_and_not_the_end() {
        let mut from = Cursor::new(b"{\"Hello\":".to_vec());
        let error = read::<Request>(&mut from).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_line_that_is_not_a_message_is_an_error() {
        let mut from = Cursor::new(b"not json\n".to_vec());
        assert_eq!(
            read::<Request>(&mut from).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn a_message_that_never_ends_is_refused_at_the_limit() {
        // No newline, and more than a message may be.
        let mut from = Cursor::new(vec![b'a'; LARGEST + 10]);
        assert_eq!(
            read::<Request>(&mut from).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
