use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use crate::config::{Session, Settings};
use crate::runtime;

const BREAKPOINT: u32 = 0x80000003;

#[derive(Debug)]
pub struct Crash {
    pub headline: String,
    pub action: &'static str,
    pub stack: Vec<String>,
    pub report: Option<PathBuf>,
}

fn matching_stack(
    log: &str,
    pid: Option<u32>,
    since: u64,
    until: u64,
    code: u32,
) -> Vec<Vec<String>> {
    let exception = format!("larp: unhandled exception 0x{code:08x} at ");
    log.split("unix time ")
        .skip(1)
        .filter_map(|record| {
            let mut lines = record.lines();
            let (time, process) = lines.next()?.split_once(", process ")?;
            let time = time.parse::<u64>().ok()?;
            let process = process.parse::<u32>().ok()?;
            if !(since..=until).contains(&time) || pid.is_some_and(|pid| pid != process) {
                return None;
            }
            let address = lines.next()?.strip_prefix(&exception)?;
            let stack = lines.filter(|line| line.starts_with("  #")).take(4);
            Some(
                std::iter::once(address.to_owned())
                    .chain(stack.map(str::to_owned))
                    .collect(),
            )
        })
        .collect()
}

fn device_reason(log: &str) -> Option<&'static str> {
    log.lines()
        .rev()
        .filter(|line| line.contains("device removed:"))
        .find_map(|line| {
            if line.contains("0x887A0006") || line.contains("0x887a0006") {
                Some("GPU hang (DXGI_ERROR_DEVICE_HUNG, 0x887A0006)")
            } else if line.contains("0x887A0007") || line.contains("0x887a0007") {
                Some("GPU reset (DXGI_ERROR_DEVICE_RESET, 0x887A0007)")
            } else {
                None
            }
        })
}

fn compatibility_message(log: &str, graphics: &crate::config::Graphics) -> Option<String> {
    use crate::config::{FrameGeneration, Upscaler};
    if graphics.upscaler == Upscaler::Fsr
        && (log.contains("FSR not there:")
            || log.contains("upscaler (FidelityFX): a call failed")
            || log.contains("dlss           not used:"))
    {
        return Some("FSR unavailable. Check FidelityFX in Settings and review the session log for the device or hook error.".into());
    }
    if graphics.generation == FrameGeneration::XeSS {
        for line in log.lines().rev() {
            if let Some((_, why)) = line.split_once("XeSS frame generation: ")
                && (why.contains("not loaded")
                    || why.contains("presenting without it")
                    || why.contains("another kind")
                    || why.contains("could not be tagged"))
            {
                return Some(format!(
                    "XeSS FG · {}. Check the FG component and driver.",
                    why.chars().take(200).collect::<String>()
                ));
            }
        }
    }
    None
}

pub fn compatibility_error(session: &Session) -> Option<String> {
    let graphics = session.graphics.as_ref()?;

    let live = runtime::session_log(session);
    let read = |path: &std::path::Path| {
        runtime::read_log(path)
            .ok()
            .and_then(|log| compatibility_message(&log, graphics))
    };
    read(&live).or_else(|| {
        if live != session.console_log {
            read(&session.console_log)
        } else {
            None
        }
    })
}

pub fn for_session(settings: &Settings, session: &Session) -> Option<Crash> {
    let code = u32::from_ne_bytes(session.exit_code?.to_ne_bytes());
    if code == 0 {
        return None;
    }
    let (label, action) = match code {
        BREAKPOINT => (
            "Title/runtime breakpoint",
            "Open the session log and stack report. Compare the recorded launch inputs against the stable build before testing again.",
        ),
        0x887a0005 | 0x887a0006 => (
            "D3D12 device removed or hung",
            "Open the session log and look for the device-removal reason and any DRED breadcrumbs.",
        ),
        0xc0000135 => (
            "Windows loader could not find a DLL",
            "Check the selected runtime and its dependencies in Setup. This exit can occur before a runtime log is created.",
        ),
        0xc0000005 => (
            "Access violation",
            "Use the faulting module and stack report to identify the failing component.",
        ),
        _ => (
            "Runtime failed",
            "Check the session log for the last completed startup or rendering step.",
        ),
    };
    let mut crash = Crash {
        headline: format!("{label} (0x{code:08X})"),
        action,
        stack: Vec::new(),
        report: None,
    };
    if code == 0x887a0005 || code == 0x887a0006 {
        for path in [runtime::session_log(session), session.console_log.clone()] {
            if let Ok(log) = runtime::read_log(&path)
                && let Some(reason) = device_reason(&log)
            {
                crash.headline = format!("{reason} · exit 0x{code:08X}");
                crash.action = if log.contains("no breadcrumbs") {
                    "DRED breadcrumbs were unavailable. Keep the session log and repeat with frame generation off to isolate presentation."
                } else {
                    "Review the session log for DRED breadcrumbs and any page-fault address."
                };
                break;
            }
        }
    }
    if let Some(reason) = compatibility_error(session) {
        crash.headline.push_str(&format!(" · {reason}"));
    }
    // Older launcher sessions lack a PID. Only attribute a unique matching
    // exception at the time the session's own console log stopped updating.
    let Some((started, stopped)) = session
        .id
        .split('-')
        .next()
        .and_then(|time| time.parse::<u64>().ok())
        .zip(session.exit_unix.or_else(|| {
            fs::metadata(&session.console_log)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|time| time.as_secs())
        }))
    else {
        return Some(crash);
    };
    let since = started / 1000;
    let since = if session.pid.is_some() {
        since
    } else {
        since.max(stopped.saturating_sub(2))
    };
    let until = stopped.saturating_add(2);
    let data = session.data_dir.as_ref().unwrap_or(&settings.data);
    let mut matches = fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .flat_map(|entry| {
            let path = entry.path().join("crashes.log");
            let stacks = runtime::read_log(&path)
                .map(|log| matching_stack(&log, session.pid, since, until, code))
                .unwrap_or_default();
            stacks.into_iter().map(move |stack| (path.clone(), stack))
        });
    if let Some((report, stack)) = matches.next()
        && matches.next().is_none()
    {
        crash.report = Some(report);
        crash.stack = stack;
    }
    Some(crash)
}

#[cfg(test)]
mod tests {
    #[test]
    fn report_only_requested_components() {
        let mut g = crate::config::Graphics::default();
        let log = "dlss           FSR not there: missing";
        assert!(super::compatibility_message(log, &g).is_some());
        g.upscaler = crate::config::Upscaler::Native;
        assert!(super::compatibility_message(log, &g).is_none());
        let log = "XeSS frame generation: not supported on this device; presenting without it";
        assert!(super::compatibility_message(log, &g).is_none());
        g.generation = crate::config::FrameGeneration::XeSS;
        assert!(
            super::compatibility_message(log, &g)
                .unwrap()
                .contains("not supported")
        );
    }
    #[test]
    fn device_removal_preserves_underlying_hresult() {
        assert_eq!(super::device_reason("Present failed (0x887a0005)"), None);
        assert!(
            super::device_reason("GPU failure; device removed: hung (0x887A0006)")
                .unwrap()
                .contains("DEVICE_HUNG")
        );
    }
    use super::*;

    #[test]
    fn separates_two_breakpoints_and_ignores_an_unrelated_device_exit() {
        let log = concat!(
            "unix time 10, process 33\nlarp: unhandled exception 0x887a0005 at driver.dll+0x40\n\n",
            "unix time 20, process 44\nlarp: unhandled exception 0x80000003 at title.dll+0x10\n",
            "  #0  title.dll+0x10\n  #1  title.dll+0x11\n\n",
            "unix time 26, process 55\nlarp: unhandled exception 0x80000003 at title.dll+0x10\n",
            "  #0  title.dll+0x10\n  #1  title.dll+0x12\n",
        );
        let first = matching_stack(log, Some(44), 8, 40, BREAKPOINT);
        assert_eq!(
            first,
            [[
                "title.dll+0x10",
                "  #0  title.dll+0x10",
                "  #1  title.dll+0x11"
            ]]
        );
        let legacy = matching_stack(log, None, 24, 28, BREAKPOINT);
        assert_eq!(legacy, matching_stack(log, Some(55), 8, 40, BREAKPOINT));
        assert_eq!(legacy[0][2], "  #1  title.dll+0x12");
        assert!(matching_stack(log, Some(33), 8, 40, BREAKPOINT).is_empty());
    }
}
