//! TZif files (RFC 8536, versions 1 to 4): transitions, local time types, and the POSIX footer.

use crate::posix::Posix;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tzif {
    transitions: Vec<i64>,
    type_of_transition: Vec<u8>,
    /// Seconds east of UTC for each local time type.
    offsets: Vec<i32>,
    footer: Option<Posix>,
}

struct Counts {
    isut: usize,
    isstd: usize,
    leap: usize,
    time: usize,
    types: usize,
    chars: usize,
}

impl Counts {
    fn data_len(&self, time_size: usize) -> Option<usize> {
        let transitions = self.time.checked_mul(time_size + 1)?;
        let types = self.types.checked_mul(6)?;
        let leaps = self.leap.checked_mul(time_size + 4)?;
        transitions
            .checked_add(types)?
            .checked_add(self.chars)?
            .checked_add(leaps)?
            .checked_add(self.isstd)?
            .checked_add(self.isut)
    }
}

const HEADER_LEN: usize = 44;

impl Tzif {
    pub fn parse(bytes: &[u8]) -> Result<Tzif, String> {
        let (version, counts) = header(bytes)?;
        let v1_len = counts
            .data_len(4)
            .ok_or("TZif counts overflow")?
            .checked_add(HEADER_LEN)
            .ok_or("TZif counts overflow")?;
        if version == 0 {
            let data = bytes.get(HEADER_LEN..v1_len).ok_or("TZif data truncated")?;
            return Tzif::from_data(data, &counts, 4, None);
        }
        let rest = bytes.get(v1_len..).ok_or("TZif data truncated")?;
        let (_, counts) = header(rest)?;
        let end = counts
            .data_len(8)
            .and_then(|len| len.checked_add(HEADER_LEN))
            .ok_or("TZif counts overflow")?;
        let data = rest.get(HEADER_LEN..end).ok_or("TZif data truncated")?;
        let footer = footer(&rest[end..])?;
        Tzif::from_data(data, &counts, 8, footer)
    }

    fn from_data(
        data: &[u8],
        counts: &Counts,
        time_size: usize,
        footer: Option<Posix>,
    ) -> Result<Tzif, String> {
        if counts.types == 0 {
            return Err("TZif has no local time types".into());
        }
        let (times, rest) = data.split_at(counts.time * time_size);
        let (indices, rest) = rest.split_at(counts.time);
        let types = &rest[..counts.types * 6];
        let transitions: Vec<i64> = times
            .chunks_exact(time_size)
            .map(|chunk| {
                let mut wide = [0u8; 8];
                wide[8 - time_size..].copy_from_slice(chunk);
                match time_size {
                    4 => i64::from(i32::from_be_bytes([wide[4], wide[5], wide[6], wide[7]])),
                    _ => i64::from_be_bytes(wide),
                }
            })
            .collect();
        if transitions.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err("TZif transitions are not ascending".into());
        }
        if indices
            .iter()
            .any(|index| usize::from(*index) >= counts.types)
        {
            return Err("TZif transition refers to a missing local time type".into());
        }
        let offsets: Vec<i32> = types
            .as_chunks::<6>()
            .0
            .iter()
            .map(|[a, b, c, d, _, _]| i32::from_be_bytes([*a, *b, *c, *d]))
            .collect();
        if offsets
            .iter()
            .any(|offset| offset.unsigned_abs() >= 26 * 3_600)
        {
            return Err("TZif offset out of range".into());
        }
        Ok(Tzif {
            transitions,
            type_of_transition: indices.to_vec(),
            offsets,
            footer,
        })
    }

    pub fn offset_at(&self, utc_secs: i64) -> i32 {
        let after_last = self.transitions.last().is_none_or(|last| utc_secs >= *last);
        if after_last && let Some(footer) = &self.footer {
            return footer.offset_at(utc_secs);
        }
        match self.transitions.partition_point(|at| *at <= utc_secs) {
            // Before the first transition RFC 8536 uses local time type 0.
            0 => self.offsets[0],
            count => self.offsets[usize::from(self.type_of_transition[count - 1])],
        }
    }
}

fn header(bytes: &[u8]) -> Result<(u8, Counts), String> {
    let header = bytes.get(..HEADER_LEN).ok_or("TZif header truncated")?;
    if &header[..4] != b"TZif" {
        return Err("not a TZif file".into());
    }
    let version = match header[4] {
        0 => 0,
        b'2'..=b'4' => header[4] - b'0',
        other => return Err(format!("unsupported TZif version {other}")),
    };
    let count = |index: usize| {
        let at = 20 + index * 4;
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]) as usize
    };
    Ok((
        version,
        Counts {
            isut: count(0),
            isstd: count(1),
            leap: count(2),
            time: count(3),
            types: count(4),
            chars: count(5),
        },
    ))
}

fn footer(bytes: &[u8]) -> Result<Option<Posix>, String> {
    let Some(rest) = bytes.strip_prefix(b"\n") else {
        return Err("TZif footer missing".into());
    };
    let end = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("TZif footer unterminated")?;
    let text = std::str::from_utf8(&rest[..end]).map_err(|_| "TZif footer is not UTF-8")?;
    if text.is_empty() {
        return Ok(None);
    }
    Posix::parse(text).map(Some)
}
