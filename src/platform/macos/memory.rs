use std::mem::size_of;

use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer};

struct MemorySweepTargetIvars {
    on_tick: Box<dyn Fn()>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no special subclassing requirements.
    // - `MemorySweepTarget` does not implement `Drop` and is strictly main-thread-only.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DrieIceMemorySweepTarget"]
    #[ivars = MemorySweepTargetIvars]
    struct MemorySweepTarget;

    impl MemorySweepTarget {
        #[unsafe(method(handleTick:))]
        fn handle_tick(&self, _timer: &NSTimer) {
            (self.ivars().on_tick)();
        }
    }

    unsafe impl NSObjectProtocol for MemorySweepTarget {}
);

impl MemorySweepTarget {
    fn new(mtm: MainThreadMarker, on_tick: impl Fn() + 'static) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(MemorySweepTargetIvars {
            on_tick: Box::new(on_tick),
        });
        // SAFETY: Standard `-[NSObject init]` on allocated `MemorySweepTarget`.
        unsafe { msg_send![super(this), init] }
    }
}

/// Periodic main-run-loop timer that drives idle/LRU tab suspension sweeps.
///
/// Automatically invalidates its `NSTimer` on `stop()` and `Drop` so the run loop
/// releases the timer target cleanly with zero retain cycles.
pub struct MemorySweeper {
    timer: Option<Retained<NSTimer>>,
    _target: Retained<MemorySweepTarget>,
}

impl MemorySweeper {
    /// Starts a repeating timer on `NSRunLoop::mainRunLoop()` in `NSRunLoopCommonModes`.
    pub fn start(
        mtm: MainThreadMarker,
        interval_secs: f64,
        on_tick: impl Fn() + 'static,
    ) -> Self {
        let interval = if interval_secs.is_finite() {
            interval_secs.clamp(1.0, 86_400.0)
        } else {
            15.0
        };
        let target = MemorySweepTarget::new(mtm, on_tick);

        // SAFETY:
        // - `target` implements `handleTick:` matching the selector `sel!(handleTick:)`.
        // - Scheduling on `mainRunLoop` guarantees `handle_tick` runs on the main thread.
        let timer = unsafe {
            let timer = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                interval,
                &target,
                sel!(handleTick:),
                None,
                true,
            );
            timer.setTolerance((interval * 0.15).clamp(0.5, 5.0));
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };

        Self {
            timer: Some(timer),
            _target: target,
        }
    }

    /// Stops and invalidates the repeating timer. Idempotent.
    pub fn stop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
    }
}

impl Drop for MemorySweeper {
    fn drop(&mut self) {
        self.stop();
    }
}

#[repr(C)]
#[derive(Default)]
struct TimeValue {
    seconds: i32,
    microseconds: i32,
}

#[repr(C)]
#[derive(Default)]
struct MachTaskBasicInfo {
    virtual_size: u64,
    resident_size: u64,
    resident_size_max: u64,
    user_time: TimeValue,
    system_time: TimeValue,
    policy: i32,
    suspend_count: i32,
}

const MACH_TASK_BASIC_INFO: u32 = 20;
const KERN_SUCCESS: i32 = 0;

extern "C" {
    static mach_task_self_: u32;
    fn task_info(
        target_task: u32,
        flavor: u32,
        task_info_out: *mut MachTaskBasicInfo,
        task_info_out_cnt: *mut u32,
    ) -> i32;
}

/// Returns the current UI process resident set size (RSS) in bytes using macOS
/// `task_info(MACH_TASK_BASIC_INFO)` with zero subprocesses or external crates.
pub fn current_rss_bytes() -> Option<u64> {
    let mut info = MachTaskBasicInfo::default();
    let mut count = (size_of::<MachTaskBasicInfo>() / size_of::<u32>()) as u32;

    // SAFETY: `info` and `count` match the kernel's `mach_task_basic_info` layout and count.
    let status = unsafe { task_info(mach_task_self_, MACH_TASK_BASIC_INFO, &mut info, &mut count) };
    if status == KERN_SUCCESS {
        Some(info.resident_size)
    } else {
        None
    }
}
