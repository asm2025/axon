//! The associated data that binds a sealed value to its row.

use uuid::Uuid;

/// Where a sealed value is stored: table, column and row id. A value sealed for one place does
/// not open in another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aad {
    table: &'static str,
    column: &'static str,
    row: Uuid,
}

impl Aad {
    /// The place of a value. Pass an id newtype's `as_uuid()` as `row`.
    #[must_use]
    pub const fn new(table: &'static str, column: &'static str, row: Uuid) -> Self {
        Self { table, column, row }
    }

    /// The table.
    #[must_use]
    pub const fn table(&self) -> &'static str {
        self.table
    }

    /// The column.
    #[must_use]
    pub const fn column(&self) -> &'static str {
        self.column
    }

    /// Appends `len(table) ‖ table ‖ len(column) ‖ column ‖ row`, lengths as `u64` big-endian, so
    /// no two places share an encoding.
    pub(crate) fn encode_into(&self, out: &mut Vec<u8>) {
        for text in [self.table, self.column] {
            out.extend_from_slice(&(text.len() as u64).to_be_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        out.extend_from_slice(self.row.as_bytes());
    }
}
