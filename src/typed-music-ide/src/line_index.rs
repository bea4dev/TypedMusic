//! Byte offsets to lines and columns and back. Columns count UTF-16 code units, which
//! is what LSP speaks by default.

/// A zero-based line and UTF-16 column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineColumn {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone)]
pub struct LineIndex {
    /// Byte offset of the start of each line.
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> LineIndex {
        let mut starts = vec![0];
        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\n' => starts.push(index + 1),
                b'\r' if bytes.get(index + 1) != Some(&b'\n') => starts.push(index + 1),
                _ => {}
            }
            index += 1;
        }
        LineIndex { starts }
    }

    /// The line and column of a byte offset (clamped to the text).
    pub fn position(&self, text: &str, offset: usize) -> LineColumn {
        let offset = floor_boundary(text, offset.min(text.len()));
        let line = self.starts.partition_point(|&start| start <= offset) - 1;
        let start = self.starts[line];
        let column = text[start..offset].encode_utf16().count();
        LineColumn {
            line: line as u32,
            column: column as u32,
        }
    }

    /// The byte offset of a line and column; past the end of a line is its end.
    pub fn offset(&self, text: &str, position: LineColumn) -> usize {
        let Some(&start) = self.starts.get(position.line as usize) else {
            return text.len();
        };
        let end = self
            .starts
            .get(position.line as usize + 1)
            .copied()
            .unwrap_or(text.len());
        let line = &text[start..end];
        let line = line.trim_end_matches(['\n', '\r']);
        let mut units = 0u32;
        for (byte, character) in line.char_indices() {
            if units >= position.column {
                return start + byte;
            }
            units += character.len_utf16() as u32;
        }
        start + line.len()
    }
}

fn floor_boundary(text: &str, mut offset: usize) -> usize {
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let text = "ab\nｃΔ7 x\r\nlast";
        let index = LineIndex::new(text);
        for offset in [0, 1, 3, 6, 8, 11, 13, text.len()] {
            if !text.is_char_boundary(offset) {
                continue;
            }
            let position = index.position(text, offset);
            assert_eq!(index.offset(text, position), offset, "{offset} {position:?}");
        }
        assert_eq!(index.position(text, 8), LineColumn { line: 1, column: 2 });
        assert_eq!(index.position(text, text.len()), LineColumn { line: 2, column: 4 });
    }
}
