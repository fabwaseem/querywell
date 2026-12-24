// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

//! Holds a streamed result. Rows are appended in encoded form and grouped into fixed-size
//! chunks. Past a memory budget, sealed chunks move to a temporary file that the system
//! deletes when the result closes.
use super::value::{Column, RowReader};
use crate::error::Result;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Arc;

pub const CHUNK_ROWS: usize = 256;
const CACHE_CHUNKS: usize = 32;

enum Data {
    Memory(Arc<Vec<u8>>),
    Disk { offset: u64, len: usize },
}

struct Chunk {
    data: Data,
    /// End offset of each row inside the chunk.
    ends: Box<[u32]>,
}

pub struct Store {
    pub columns: Arc<Vec<Column>>,
    chunks: Vec<Chunk>,
    open: Vec<u8>,
    open_ends: Vec<u32>,
    memory: usize,
    budget: usize,
    spill: Option<File>,
    spill_len: u64,
    first_in_memory: usize,
    cache: VecDeque<(usize, Arc<Vec<u8>>)>,
}

impl Store {
    pub fn new(columns: Vec<Column>, budget: usize) -> Self {
        Self {
            columns: Arc::new(columns),
            chunks: Vec::new(),
            open: Vec::new(),
            open_ends: Vec::with_capacity(CHUNK_ROWS),
            memory: 0,
            budget,
            spill: None,
            spill_len: 0,
            first_in_memory: 0,
            cache: VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.chunks.len() * CHUNK_ROWS + self.open_ends.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn spilled_bytes(&self) -> u64 {
        self.spill_len
    }

    pub fn push(&mut self, row: &[u8]) -> Result<()> {
        self.open.extend_from_slice(row);
        self.open_ends.push(self.open.len() as u32);
        if self.open_ends.len() == CHUNK_ROWS {
            self.seal()?;
        }
        Ok(())
    }

    fn seal(&mut self) -> Result<()> {
        let mut data = std::mem::take(&mut self.open);
        data.shrink_to_fit();
        self.memory += data.len();
        self.open.reserve(data.len());
        let ends = std::mem::replace(&mut self.open_ends, Vec::with_capacity(CHUNK_ROWS));
        self.chunks.push(Chunk {
            data: Data::Memory(Arc::new(data)),
            ends: ends.into(),
        });
        while self.memory > self.budget && self.first_in_memory < self.chunks.len() {
            self.spill_one()?;
        }
        Ok(())
    }

    fn spill_one(&mut self) -> Result<()> {
        let i = self.first_in_memory;
        self.first_in_memory += 1;
        if self.spill.is_none() {
            self.spill = Some(tempfile::tempfile()?);
        }
        let (Data::Memory(bytes), Some(file)) = (&self.chunks[i].data, self.spill.as_mut()) else {
            return Ok(());
        };
        let bytes = bytes.clone();
        file.seek(SeekFrom::Start(self.spill_len))?;
        file.write_all(&bytes)?;
        self.chunks[i].data = Data::Disk {
            offset: self.spill_len,
            len: bytes.len(),
        };
        self.spill_len += bytes.len() as u64;
        self.memory -= bytes.len();
        Ok(())
    }

    fn chunk(&mut self, i: usize) -> Result<Arc<Vec<u8>>> {
        let (offset, len) = match &self.chunks[i].data {
            Data::Memory(d) => return Ok(d.clone()),
            Data::Disk { offset, len } => (*offset, *len),
        };
        if let Some((_, d)) = self.cache.iter().find(|(n, _)| *n == i) {
            return Ok(d.clone());
        }
        let mut buf = vec![0; len];
        if let Some(file) = self.spill.as_mut() {
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut buf)?;
        }
        let data = Arc::new(buf);
        self.cache.push_back((i, data.clone()));
        if self.cache.len() > CACHE_CHUNKS {
            self.cache.pop_front();
        }
        Ok(data)
    }

    /// Calls `f` with one row. Returns `None` when the row does not exist.
    pub fn with_row<T>(&mut self, row: usize, f: impl FnOnce(RowReader) -> T) -> Result<Option<T>> {
        if row >= self.len() {
            return Ok(None);
        }
        let (c, r) = (row / CHUNK_ROWS, row % CHUNK_ROWS);
        if c == self.chunks.len() {
            let start = if r == 0 {
                0
            } else {
                self.open_ends[r - 1] as usize
            };
            let end = self.open_ends[r] as usize;
            return Ok(Some(f(RowReader::new(&self.open[start..end]))));
        }
        let data = self.chunk(c)?;
        let ends = &self.chunks[c].ends;
        let start = if r == 0 { 0 } else { ends[r - 1] as usize };
        Ok(Some(f(RowReader::new(&data[start..ends[r] as usize]))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::value::{Kind, RowWriter};

    fn fill(budget: usize, rows: usize) -> Store {
        let mut s = Store::new(vec![Column::new("n", "int", Kind::Int)], budget);
        let mut w = RowWriter::default();
        for i in 0..rows {
            w.clear();
            w.text(Kind::Int, &i.to_string());
            w.text(Kind::Text, &format!("row {i}"));
            s.push(w.as_bytes()).unwrap();
        }
        s
    }

    #[test]
    fn random_access_with_and_without_spill() {
        for budget in [usize::MAX, 20_000, 0] {
            let mut s = fill(budget, 10_001);
            assert_eq!(s.len(), 10_001);
            assert_eq!(s.spilled_bytes() > 0, budget != usize::MAX);
            for i in [0, 255, 256, 257, 5_000, 9_999, 10_000] {
                let t = s
                    .with_row(i, |mut r| {
                        r.next();
                        r.next().unwrap().text().into_owned()
                    })
                    .unwrap();
                assert_eq!(t.as_deref(), Some(format!("row {i}").as_str()));
            }
            assert!(s.with_row(10_001, |_| ()).unwrap().is_none());
        }
    }
}
