//! What one command printed: the first and the last part of each stream are
//! kept, however much there is, and the reports the pool itself adds to stderr
//! (the shell's PID, a session's state) are taken out.

use crate::re;
use crate::redact::redact;

/// The head and the tail of a stream of any length.
#[derive(Clone, Debug)]
pub struct Capture {
    head: Vec<u8>,
    tail: Vec<u8>,
    room: usize,
    omitted: usize,
}

impl Capture {
    /// Keeps enough for `limit` bytes of result after redaction.
    pub fn new(limit: usize) -> Self {
        Capture { head: Vec::new(), tail: Vec::new(), room: limit.max(1024) * 2, omitted: 0 }
    }

    pub fn push(&mut self, mut bytes: &[u8]) {
        let free = self.room - self.head.len();
        if free > 0 {
            let taken = free.min(bytes.len());
            self.head.extend_from_slice(&bytes[..taken]);
            bytes = &bytes[taken..];
        }
        self.tail.extend_from_slice(bytes);
        if self.tail.len() > self.room * 2 {
            let cut = self.tail.len() - self.room;
            self.tail.drain(..cut);
            self.omitted += cut;
        }
    }

    /// The redacted text, at most about `limit` bytes, and whether it was cut.
    /// Redaction comes first: a cut can leave half a secret behind.
    pub fn text(&self, limit: usize) -> (String, bool) {
        if self.omitted == 0 {
            let whole = redact(&String::from_utf8_lossy(&[&self.head[..], &self.tail[..]].concat()));
            if whole.len() <= limit {
                return (whole, false);
            }
            let head = &whole[..whole.floor_char_boundary(limit * 6 / 10)];
            let tail = &whole[whole.ceil_char_boundary(whole.len() - limit * 4 / 10)..];
            return (join(head, tail, whole.len() - head.len() - tail.len(), limit), true);
        }
        let (head, tail) = (redact(&String::from_utf8_lossy(&self.head)), redact(&String::from_utf8_lossy(&self.tail)));
        let first = &head[..head.floor_char_boundary(limit * 6 / 10)];
        let last = &tail[tail.ceil_char_boundary(tail.len().saturating_sub(limit * 4 / 10))..];
        let omitted = self.omitted + (head.len() - first.len()) + (tail.len() - last.len());
        (join(first, last, omitted, limit), true)
    }
}

fn join(head: &str, tail: &str, omitted: usize, limit: usize) -> String {
    format!("{head}\n[... {omitted} bytes omitted; capped at {limit} bytes per stream ...]\n{tail}")
}

/// Printed first on stderr by every command: the shell's PID and start time.
pub const PID_REPORT: &str =
    r#"printf '\036SSHH %s %s\n' "$$" "$(sed 's/.*) //' /proc/$$/stat 2>/dev/null | cut -d' ' -f20)" >&2"#;
const LEAD: u8 = 0x1e;

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteShell {
    pub pid: u32,
    /// Start time in clock ticks, empty when `/proc` is not there.
    pub start: String,
}

/// Splits stderr into the PID report, the command's own output and a trailer.
pub struct Stderr {
    first: Option<Vec<u8>>,
    marker: Option<Vec<u8>>,
    held: Vec<u8>,
    trailer: Option<Vec<u8>>,
    trailer_max: usize,
    pub shell: Option<RemoteShell>,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

impl Stderr {
    pub fn new(marker: Option<&str>, trailer_max: usize) -> Self {
        Stderr {
            first: Some(Vec::new()),
            marker: marker.map(|marker| marker.as_bytes().to_vec()),
            held: Vec::new(),
            trailer: None,
            trailer_max,
            shell: None,
        }
    }

    /// The command's own bytes in this chunk.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        let Some(first) = &mut self.first else { return self.pass(bytes) };
        first.extend_from_slice(bytes);
        if first[0] == LEAD && !first.contains(&b'\n') && first.len() <= 256 {
            return Vec::new();
        }
        self.open()
    }

    /// The first line is complete: take the PID report off it.
    fn open(&mut self) -> Vec<u8> {
        let Some(first) = self.first.take() else { return Vec::new() };
        let line_end = first.iter().position(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        let line = String::from_utf8_lossy(&first[..line_end]).into_owned();
        match re!(r"^\x1eSSHH (\d+) ?(\d*)\r?\n$").captures(&line) {
            Some(found) => {
                self.shell = found[1].parse().ok().map(|pid| RemoteShell { pid, start: found[2].to_string() });
                self.pass(&first[line_end..])
            }
            None => self.pass(&first),
        }
    }

    fn pass(&mut self, bytes: &[u8]) -> Vec<u8> {
        let Some(marker) = &self.marker else { return bytes.to_vec() };
        if let Some(trailer) = &mut self.trailer {
            if trailer.len() <= self.trailer_max {
                trailer.extend_from_slice(bytes);
            }
            return Vec::new();
        }
        self.held.extend_from_slice(bytes);
        if let Some(at) = find(&self.held, marker) {
            self.trailer = Some(self.held[at + marker.len()..].to_vec());
            self.held.truncate(at);
            return std::mem::take(&mut self.held);
        }
        // A marker may be split across chunks: hold its possible beginning.
        let ready = self.held.len().saturating_sub(marker.len() - 1);
        self.held.drain(..ready).collect()
    }

    /// The stream ended: what was still held back belongs to the command.
    pub fn finish(&mut self) -> Vec<u8> {
        let mut rest = self.open();
        rest.append(&mut self.held);
        rest
    }

    /// The trailer, unless it is too long to be whole.
    pub fn trailer(&self) -> Option<String> {
        self.trailer.as_ref().filter(|trailer| trailer.len() <= self.trailer_max).map(|trailer| String::from_utf8_lossy(trailer).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_head_and_the_tail() {
        let mut capture = Capture::new(1000);
        for index in 0..100_000 {
            capture.push(format!("line {index}\n").as_bytes());
        }
        let (text, cut) = capture.text(1000);
        assert!(cut && text.starts_with("line 0\n") && text.ends_with("line 99999\n") && text.len() < 1200);
        assert!(capture.tail.len() <= 4000);

        let mut small = Capture::new(1000);
        small.push("中文".as_bytes());
        assert_eq!(small.text(1000), ("中文".to_string(), false));
        small.push("字".repeat(500).as_bytes());
        assert!(small.text(1000).1);
    }

    #[test]
    fn takes_the_reports_out_at_any_chunk_size() {
        let stream = "\x1eSSHH 4711 99\noops\n\n\x1eSTATE_1\n/srv\nexport A='1'\n";
        for size in 1..stream.len() {
            let mut stderr = Stderr::new(Some("\n\x1eSTATE_1\n"), 1000);
            let mut own: Vec<u8> = stream.as_bytes().chunks(size).flat_map(|chunk| stderr.push(chunk)).collect();
            own.extend(stderr.finish());
            assert_eq!(String::from_utf8(own).unwrap(), "oops\n", "chunks of {size}");
            assert_eq!(stderr.shell, Some(RemoteShell { pid: 4711, start: "99".into() }));
            assert_eq!(stderr.trailer().as_deref(), Some("/srv\nexport A='1'\n"));
        }
        // A shell without the report (a forced command, another system).
        let mut plain = Stderr::new(None, 0);
        let mut own = plain.push(b"\x1enot ours");
        own.extend(plain.finish());
        assert_eq!((own, plain.shell), (b"\x1enot ours".to_vec(), None));
    }
}
