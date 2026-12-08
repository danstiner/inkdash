use esp_idf_svc::sys;

/// Logs the free and lowest-ever free bytes of internal RAM and PSRAM.
pub fn log(when: &str) {
    let (internal, psram) = (sys::MALLOC_CAP_INTERNAL, sys::MALLOC_CAP_SPIRAM);
    // SAFETY: the heap_caps_get_* calls only read allocator counters and take any capability mask.
    let (i_free, i_low, p_free, p_low) = unsafe {
        (
            sys::heap_caps_get_free_size(internal),
            sys::heap_caps_get_minimum_free_size(internal),
            sys::heap_caps_get_free_size(psram),
            sys::heap_caps_get_minimum_free_size(psram),
        )
    };
    log::info!(
        "heap [{when}]: internal free {i_free} (lowest {i_low}), psram free {p_free} (lowest {p_low})"
    );
}
