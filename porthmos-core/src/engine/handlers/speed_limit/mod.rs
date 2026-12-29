use super::super::Engine;

impl Engine {
    pub(crate) fn set_speed_limit(&mut self, bytes_per_second: Option<u64>) {
        let limit = bytes_per_second.filter(|rate| *rate > 0);
        self.ui_state.speed_limit = limit;
        self.remember_ui_state("remember.what.speed_limit");
        self.with_transfers(|t, cx| t.set_speed_limit(cx, limit));
    }
}

#[cfg(test)]
mod tests;
