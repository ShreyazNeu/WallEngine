//! Cancellable one-shot deadlines. The video backend has its own wake callback.
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::Duration,
};
use windows::Win32::{Foundation::*, System::Threading::*};

pub struct FrameTimer {
    timer: OwnedHandle,
    stop: OwnedHandle,
}
impl FrameTimer {
    pub fn new() -> windows::core::Result<Self> {
        // SAFETY: on success both APIs return distinct owned kernel handles.
        // Transfer each exactly once, so partial construction also closes them.
        unsafe {
            let timer = OwnedHandle::from_raw_handle(
                CreateWaitableTimerExW(
                    None,
                    None,
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )?
                .0,
            );
            let stop = OwnedHandle::from_raw_handle(CreateEventW(None, true, false, None)?.0);
            Ok(Self { timer, stop })
        }
    }
    pub fn stop(&self) -> windows::core::Result<()> {
        // SAFETY: self retains the manual reset event for the entire call.
        unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) }
    }
    pub fn wait(&self, delay: Duration) -> windows::core::Result<bool> {
        let ticks = -(delay.as_nanos().div_ceil(100).clamp(1, i64::MAX as u128) as i64);
        let handles = [
            HANDLE(self.stop.as_raw_handle()),
            HANDLE(self.timer.as_raw_handle()),
        ];
        // SAFETY: handles remain live through the wait, due time is copied,
        // and only the render worker ever arms the timer. No APC or repeat.
        unsafe {
            SetWaitableTimer(handles[1], &ticks, 0, None, None, false)?;
            match WaitForMultipleObjects(&handles, false, INFINITE) {
                WAIT_OBJECT_0 => Ok(false),
                WAIT_EVENT(1) => Ok(true),
                _ => Err(windows::core::Error::from_thread()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_wins_over_deadline() {
        let timer = FrameTimer::new().unwrap();
        assert!(timer.wait(Duration::from_millis(1)).unwrap());
        timer.stop().unwrap();
        assert!(!timer.wait(Duration::ZERO).unwrap());
    }
}
