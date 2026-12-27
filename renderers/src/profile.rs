//! Diagnostic builds only. Snapshot at lifecycle boundaries, never per frame.
use tracing::{info, warn};
use windows::{
    Win32::{
        Graphics::Dxgi::*,
        System::{ProcessStatus::*, Threading::GetCurrentProcess},
    },
    core::Interface,
};

pub fn snapshot(stage: &str, graphics: bool) {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    let size = size_of_val(&counters) as u32;
    // SAFETY: current-process pseudo handle, writable extended PSAPI buffer of the specified size.
    if let Err(error) = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut counters).cast(),
            size,
        )
    } {
        warn!(%error,stage,"PSAPI failed");
    } else {
        info!(
            stage,
            private_ws = counters.PrivateWorkingSetSize,
            commit = counters.PrivateUsage,
            shared_commit = counters.SharedCommitUsage,
            resident = counters.WorkingSetSize,
            "memory"
        );
    }
    if graphics && let Err(error) = gpu(stage) {
        warn!(%error,stage,"DXGI query failed");
    }
}

fn gpu(stage: &str) -> windows::core::Result<()> {
    // SAFETY: owned COM references outlive each synchronous node-zero query. Outputs are writable.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for index in 0.. {
            let adapter = match factory.EnumAdapters1(index) {
                Ok(a) => a.cast::<IDXGIAdapter3>()?,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(e),
            };
            let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            let mut remote = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)?;
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut remote)?;
            info!(
                stage,
                index,
                local = local.CurrentUsage,
                nonlocal = remote.CurrentUsage,
                "DXGI"
            );
        }
    }
    Ok(())
}

pub fn configure(client: &super::Client) -> super::Result<()> {
    match std::env::var("WALLENGINE_PROFILE").as_deref() {
        Ok("extra4") => client.option("hwdec-extra-frames", "4")?,
        // Compare presentation paths with the same native D3D11VA input.
        Ok("blit") => client.option("d3d11-flip", "no")?,
        Ok("gpu-next") => client.option("vo", "gpu-next")?,
        Ok("gpu-preview") => client.option("screenshot-sw", "no")?,
        Ok("baseline") => {}
        Err(std::env::VarError::NotPresent) => return Ok(()),
        _ => return Err("invalid profiling case".into()),
    }
    client.option("log-file", "target/profile-mpv.log")
}
