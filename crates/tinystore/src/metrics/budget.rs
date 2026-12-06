//! What one call read of the file so far, each count apart: the bytes it
//! copied, the samples it decodes, the statements that copied payloads. It
//! refuses nothing: a call holds of the store's memory what it reads, and
//! that memory is its one bound. A test holds a call to what it costs by
//! these counts, and `explain` says them of a call before it runs.

/// What a call has read so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Budget {
    /// The bytes copied out of the file: directories, clocks, payloads and
    /// heads.
    pub(super) bytes: usize,
    /// The samples decoded; a block answered from its summary decodes none.
    pub(super) decoded: usize,
    /// The statements that copied blocks' payloads, which a test holds to
    /// the snapshots a call takes rather than to its series.
    pub(super) copies: usize,
    /// A plan's: it counts the payloads a call would copy by their
    /// directories, and leaves them in the file.
    planning: bool,
}

impl Budget {
    /// The count of `explain`, which copies no payload.
    pub(super) fn planning() -> Budget {
        Budget { planning: true, ..Budget::default() }
    }

    pub(super) fn is_planning(&self) -> bool {
        self.planning
    }

    pub(super) fn take_bytes(&mut self, bytes: usize) {
        self.bytes = self.bytes.saturating_add(bytes);
    }

    pub(super) fn take_decoded(&mut self, samples: usize) {
        self.decoded = self.decoded.saturating_add(samples);
    }
}
