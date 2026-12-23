//! What kind of PC this is. Nothing that identifies the user is read.

#[derive(Default)]
pub struct System {
    pub os: String,
    pub cpu: String,
    pub threads: usize,
    pub memory_gb: Option<f64>,
    /// None on a PC without a battery or when unknown.
    pub on_battery: Option<bool>,
}

pub fn read() -> System {
    System {
        os: os(),
        cpu: cpu(),
        threads: std::thread::available_parallelism().map_or(0, usize::from),
        memory_gb: platform::memory_gb(),
        on_battery: platform::on_battery(),
    }
}

fn os() -> String {
    if cfg!(windows) {
        let output = std::process::Command::new("cmd")
            .args(["/c", "ver"])
            .output();
        let text = output.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        // "Microsoft Windows [Version 10.0.26100.1]", partly localized.
        text.ok()
            .and_then(|t| {
                let start = t.find("10.")?;
                Some(format!("Windows {}", t[start..].trim_end_matches(']')))
            })
            .unwrap_or_else(|| "Windows".into())
    } else {
        std::env::consts::OS.into()
    }
}

#[cfg(target_arch = "x86_64")]
fn cpu() -> String {
    use std::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return "unknown".into();
    }
    let mut name = Vec::new();
    for leaf in 0x8000_0002u32..=0x8000_0004 {
        let r = __cpuid(leaf);
        for register in [r.eax, r.ebx, r.ecx, r.edx] {
            name.extend_from_slice(&register.to_le_bytes());
        }
    }
    String::from_utf8_lossy(&name)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}

#[cfg(not(target_arch = "x86_64"))]
fn cpu() -> String {
    std::env::consts::ARCH.into()
}

#[cfg(windows)]
mod platform {
    #[repr(C)]
    #[derive(Default)]
    struct PowerStatus {
        ac_line: u8,
        battery_flag: u8,
        percent: u8,
        system_flag: u8,
        life_time: u32,
        full_life_time: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total_physical: u64,
        rest: [u64; 6],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    }

    pub fn on_battery() -> Option<bool> {
        const NO_BATTERY: u8 = 128;
        let mut status = PowerStatus::default();
        let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
        match status.ac_line {
            _ if !ok || status.battery_flag == NO_BATTERY => None,
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }

    pub fn memory_gb() -> Option<f64> {
        let mut status = MemoryStatus {
            length: std::mem::size_of::<MemoryStatus>() as u32,
            ..Default::default()
        };
        (unsafe { GlobalMemoryStatusEx(&mut status) } != 0)
            .then(|| status.total_physical as f64 / f64::from(1 << 30))
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn on_battery() -> Option<bool> {
        None
    }

    pub fn memory_gb() -> Option<f64> {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
        let kilobytes: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kilobytes / f64::from(1 << 20))
    }
}
