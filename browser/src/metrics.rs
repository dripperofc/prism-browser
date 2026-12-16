//! Medição do próprio processo: working set (memória) e CPU.
//! Amostragem sob demanda (a casca chama a cada ~2s, não a cada frame).

use std::time::Instant;

use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Converte delta de ticks (unidades de 100ns, kernel+user) + tempo de parede em %.
pub fn cpu_percent_from(ticks_delta_100ns: u64, parede_s: f64) -> f64 {
    if parede_s <= 0.0 {
        return 0.0;
    }
    (ticks_delta_100ns as f64 / 1e7) / parede_s * 100.0
}

fn tempos_ticks() -> Option<u64> {
    unsafe {
        let mut criacao = std::mem::zeroed();
        let mut saida = std::mem::zeroed();
        let mut kernel = std::mem::zeroed();
        let mut user = std::mem::zeroed();
        if GetProcessTimes(
            GetCurrentProcess(),
            &mut criacao,
            &mut saida,
            &mut kernel,
            &mut user,
        )
        .is_err()
        {
            return None;
        }
        let junta = |f: &windows::Win32::Foundation::FILETIME| {
            ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
        };
        Some(junta(&kernel) + junta(&user))
    }
}

pub fn working_set_mb() -> Option<f64> {
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..std::mem::zeroed()
        };
        let ok = K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        );
        if !ok.as_bool() {
            return None;
        }
        Some(pmc.WorkingSetSize as f64 / (1024.0 * 1024.0))
    }
}

#[derive(Default)]
pub struct ProcessMetrics {
    ultimo: Option<(Instant, u64)>,
}

impl ProcessMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    /// Percentual de CPU desde a última chamada (pode passar de 100% com várias
    /// threads; é % de 1 núcleo). Na primeira chamada retorna 0.
    pub fn cpu_percent(&mut self) -> f64 {
        let agora = Instant::now();
        let ticks_agora = match tempos_ticks() {
            Some(t) => t,
            None => return 0.0,
        };
        let r = match self.ultimo {
            Some((t0, v0)) => {
                let parede = (agora - t0).as_secs_f64();
                cpu_percent_from(ticks_agora.saturating_sub(v0), parede)
            }
            None => 0.0,
        };
        self.ultimo = Some((agora, ticks_agora));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculo_cpu() {
        // 1s de CPU em 2s de parede = 50%
        assert!((cpu_percent_from(10_000_000, 2.0) - 50.0).abs() < 1e-9);
        assert_eq!(cpu_percent_from(123, 0.0), 0.0);
    }

    #[test]
    fn memoria_do_processo_le() {
        let mb = working_set_mb().expect("working set legível");
        assert!(mb > 0.0 && mb < 100_000.0);
    }
}
