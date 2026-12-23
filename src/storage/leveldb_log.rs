//! LevelDB 32 KB WAL / MANIFEST framing and hardware-accelerated masked CRC32C.

use super::varint::push_varint;

pub const BLOCK_SIZE: usize = 32_768;
pub const HEADER_SIZE: usize = 7;
const CRC_MASK_DELTA: u32 = 0xA282_EAD8;

pub const REC_FULL: u8 = 1;
pub const REC_FIRST: u8 = 2;
pub const REC_MIDDLE: u8 = 3;
pub const REC_LAST: u8 = 4;

pub const VALUE_TYPE_DELETE: u8 = 0;
pub const VALUE_TYPE_PUT: u8 = 1;

const TAG_COMPARATOR: u8 = 1;
const TAG_LOG_NUMBER: u8 = 2;
const TAG_NEXT_FILE_NUMBER: u8 = 3;
const TAG_LAST_SEQUENCE: u8 = 4;
const TAG_PREV_LOG_NUMBER: u8 = 9;

#[inline]
pub fn mask_crc(crc: u32) -> u32 {
    crc.rotate_right(15).wrapping_add(CRC_MASK_DELTA)
}

/// Writes 32 KB block-framed LevelDB `.log` or `MANIFEST` records.
pub struct LogWriter {
    buf: Vec<u8>,
    block_offset: usize,
}

impl LogWriter {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(BLOCK_SIZE),
            block_offset: 0,
        }
    }

    pub fn add_record(&mut self, payload: &[u8]) {
        let mut left = payload.len();
        let mut offset = 0;
        let mut begin = true;

        loop {
            let mut leftover = BLOCK_SIZE - self.block_offset;
            if leftover < HEADER_SIZE {
                if leftover > 0 {
                    self.buf.resize(self.buf.len() + leftover, 0);
                }
                self.block_offset = 0;
                leftover = BLOCK_SIZE;
            }

            let avail = leftover - HEADER_SIZE;
            let frag_len = left.min(avail);
            let end = frag_len == left;

            let rtype = match (begin, end) {
                (true, true) => REC_FULL,
                (true, false) => REC_FIRST,
                (false, true) => REC_LAST,
                (false, false) => REC_MIDDLE,
            };

            let frag = &payload[offset..offset + frag_len];
            let crc_init = crc32c::crc32c(&[rtype]);
            let crc = mask_crc(crc32c::crc32c_append(crc_init, frag));

            self.buf.extend_from_slice(&crc.to_le_bytes());
            self.buf.extend_from_slice(&(frag_len as u16).to_le_bytes());
            self.buf.push(rtype);
            self.buf.extend_from_slice(frag);

            self.block_offset += HEADER_SIZE + frag_len;
            offset += frag_len;
            left -= frag_len;
            begin = false;
            if left == 0 {
                break;
            }
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

/// Encodes a LevelDB `WriteBatch` record (`<seq:u64><count:u32>[tag klen key [vlen val]]*`).
pub fn build_write_batch(seq: u64, ops: &[(u8, &[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + ops.len() * 32);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&(ops.len() as u32).to_le_bytes());
    for &(vtype, key, val) in ops {
        out.push(vtype);
        push_varint(&mut out, key.len() as u64);
        out.extend_from_slice(key);
        if vtype == VALUE_TYPE_PUT {
            push_varint(&mut out, val.len() as u64);
            out.extend_from_slice(val);
        }
    }
    out
}

/// Builds a valid single-record LevelDB `MANIFEST` pointing Chromium to `000003.log`.
pub fn build_manifest(comparator: &[u8], log_number: u64, next_file_number: u64) -> Vec<u8> {
    let mut rec = Vec::with_capacity(64);
    rec.push(TAG_COMPARATOR);
    push_varint(&mut rec, comparator.len() as u64);
    rec.extend_from_slice(comparator);
    rec.push(TAG_LOG_NUMBER);
    push_varint(&mut rec, log_number);
    rec.push(TAG_PREV_LOG_NUMBER);
    push_varint(&mut rec, 0);
    rec.push(TAG_NEXT_FILE_NUMBER);
    push_varint(&mut rec, next_file_number);
    rec.push(TAG_LAST_SEQUENCE);
    push_varint(&mut rec, 0); // 0 forces full replay of 000003.log on open

    let mut writer = LogWriter::new();
    writer.add_record(&rec);
    writer.into_bytes()
}

/// Parses framed records out of a LevelDB `.log` or `MANIFEST` byte slice.
pub fn parse_log_records(data: &[u8]) -> Vec<Vec<u8>> {
    let mut pos = 0;
    let mut recs = Vec::new();
    let mut buf = Vec::new();

    while pos + HEADER_SIZE <= data.len() {
        let rem = BLOCK_SIZE - (pos % BLOCK_SIZE);
        if rem < HEADER_SIZE {
            pos += rem;
            continue;
        }
        let len = u16::from_le_bytes([data[pos + 4], data[pos + 5]]) as usize;
        let rtype = data[pos + 6];
        pos += HEADER_SIZE;
        if pos + len > data.len() {
            break;
        }
        let chunk = &data[pos..pos + len];
        pos += len;

        match rtype {
            REC_FULL => recs.push(chunk.to_vec()),
            REC_FIRST => {
                buf.clear();
                buf.extend_from_slice(chunk);
            }
            REC_MIDDLE => buf.extend_from_slice(chunk),
            REC_LAST => {
                buf.extend_from_slice(chunk);
                recs.push(std::mem::take(&mut buf));
            }
            _ => break,
        }
    }
    recs
}
