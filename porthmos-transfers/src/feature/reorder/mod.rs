use porthmos_kernel::Context;

use super::Transfers;
use crate::rows::RowKind;

impl Transfers {
    pub fn reorder_row(&mut self, cx: &Context<'_>, kind: RowKind, earlier: bool) {
        if self.transfers.move_row(kind, earlier) {
            self.publish_transfers(cx);
        }
    }
}

#[cfg(test)]
mod tests;
