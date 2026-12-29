#[cfg(test)]
pub(crate) use porthmos_connections::health::PROBE_INTERVAL;
pub(crate) use porthmos_kernel::tasks::wait_unless_cancelled;

#[cfg(test)]
mod tests;
