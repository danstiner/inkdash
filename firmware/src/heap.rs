use esp_idf_svc::sys;

/// Internal RAM and PSRAM: free now and lowest ever, in that order.
fn snapshot() -> [usize; 4] {
    let (internal, psram) = (sys::MALLOC_CAP_INTERNAL, sys::MALLOC_CAP_SPIRAM);
    // SAFETY: the heap_caps_get_* calls only read allocator counters and take any capability mask.
    unsafe {
        [
            sys::heap_caps_get_free_size(internal),
            sys::heap_caps_get_minimum_free_size(internal),
            sys::heap_caps_get_free_size(psram),
            sys::heap_caps_get_minimum_free_size(psram),
        ]
    }
}

/// Logs the free and lowest-ever free bytes of internal RAM and PSRAM, at debug: a diagnostic.
pub fn log(when: &str) {
    let [i_free, i_low, p_free, p_low] = snapshot();
    log::debug!(
        "{when}: internal free {i_free} (lowest {i_low}), psram free {p_free} (lowest {p_low})"
    );
}

/// The same line at info, for the bench, whose log is its output.
#[cfg(feature = "bench")]
pub fn report(when: &str) {
    let [i_free, i_low, p_free, p_low] = snapshot();
    log::info!(
        "heap [{when}]: internal free {i_free} (lowest {i_low}), psram free {p_free} (lowest {p_low})"
    );
}

/// Logs the largest block of PSRAM that can be allocated now, as one line the bench prints.
#[cfg(feature = "clock")]
pub fn report_largest(when: &str) {
    // SAFETY: the call only reads allocator counters and takes any capability mask.
    let largest = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_SPIRAM) };
    log::info!("heap [{when}]: largest psram block {largest}");
}

/// The lowest free bytes of internal RAM and PSRAM since the window began (the first
/// time: since boot).
#[cfg(feature = "bench")]
pub fn lowest() -> (usize, usize) {
    // SAFETY: the heap_caps_get_* calls only read allocator counters and take any capability mask.
    unsafe {
        (
            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_INTERNAL),
            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_SPIRAM),
        )
    }
}

/// Starts a window for `lowest`, and for `log`'s lowest.
#[cfg(feature = "bench")]
pub fn window() {
    // SAFETY: the monitor calls take no arguments. Stopping one that is not running only fails.
    unsafe {
        sys::heap_caps_monitor_local_minimum_free_size_stop();
        sys::heap_caps_monitor_local_minimum_free_size_start();
    }
}

/// The line `phase` logs, and begins the next window.
#[cfg(feature = "bench")]
pub fn phase_text(when: &str) -> String {
    let (i_low, p_low) = lowest();
    // SAFETY: the heap_caps_get_free_size calls only read allocator counters.
    let (i_free, p_free) = unsafe {
        (
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL),
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM),
        )
    };
    window();
    format!(
        "heap [{when}]: internal free {i_free}, lowest in phase {i_low}, \
         psram free {p_free}, lowest in phase {p_low}"
    )
}

/// Logs the free bytes and the lowest since the last window began, then begins the next.
#[cfg(feature = "bench")]
pub fn phase(when: &str) {
    log::info!("{}", phase_text(when));
}

/// Free bytes of this task's stack at its fullest so far.
pub fn stack_left() -> usize {
    // SAFETY: a null handle asks for the calling task.
    unsafe { esp_idf_svc::sys::uxTaskGetStackHighWaterMark(core::ptr::null_mut()) as usize }
}
