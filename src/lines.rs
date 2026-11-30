//! Cuts a byte stream into lines. The BLE commands and the serial console
//! both arrive in pieces, so they share this.

/// The buffer grew past its limit before a line ended; it was emptied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TooLong;

/// Collects bytes until a line ends. A trailing `\r` is dropped and empty
/// lines are skipped, so `\r\n` and `\n` both work.
pub struct LineAssembler {
    buffer: Vec<u8>,
    limit: usize,
    cr_ends_line: bool,
}

impl LineAssembler {
    /// Lines end at `\n`. If more than `limit` bytes are waiting, the buffer
    /// is emptied and [`TooLong`] comes back.
    pub const fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            limit,
            cr_ends_line: false,
        }
    }

    /// Lines also end at a lone `\r`, as some serial terminals send on Enter.
    pub const fn ending_at_cr_too(mut self) -> Self {
        self.cr_ends_line = true;
        self
    }

    /// Adds `bytes` and returns every line they complete, oldest first.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, TooLong> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() > self.limit {
            self.buffer.clear();
            return Err(TooLong);
        }
        let mut lines = Vec::new();
        while let Some(end) = self
            .buffer
            .iter()
            .position(|byte| *byte == b'\n' || (self.cr_ends_line && *byte == b'\r'))
        {
            let mut line: Vec<u8> = self.buffer.drain(..=end).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        Ok(lines)
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_pieces_and_splits_coalesced_lines() {
        let mut lines = LineAssembler::new(64);
        assert!(lines.push(b"PI").unwrap().is_empty());
        assert_eq!(
            lines.push(b"NG\r\n\nINFO\n").unwrap(),
            vec![b"PING".to_vec(), b"INFO".to_vec()]
        );
    }

    #[test]
    fn a_lone_cr_ends_a_line_only_when_asked() {
        let mut lf = LineAssembler::new(64);
        assert!(lf.push(b"a\rb").unwrap().is_empty());
        assert_eq!(lf.push(b"\n").unwrap(), vec![b"a\rb".to_vec()]);
        let mut cr = LineAssembler::new(64).ending_at_cr_too();
        assert_eq!(
            cr.push(b"BTN:PAIR\rBTN:LEFT\r\n").unwrap(),
            vec![b"BTN:PAIR".to_vec(), b"BTN:LEFT".to_vec()]
        );
    }

    #[test]
    fn overflow_empties_the_buffer_and_recovers() {
        let mut lines = LineAssembler::new(8);
        assert_eq!(lines.push(b"123456789"), Err(TooLong));
        assert_eq!(lines.push(b"ok\n").unwrap(), vec![b"ok".to_vec()]);
    }
}
