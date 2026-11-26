use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wuwa_io::{
    FramePool, FrameSource, InputEvent, InputSink, KeyCode, MouseButton, NormPoint, NormRect,
};
use wuwa_vision::{TemplateRegistry, find_template, sample_region_color};

use crate::profile::CombatProfile;

/// Live telemetry for the auto-combat engine.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CombatStats {
    pub running: bool,
    pub profile: String,
    pub active_slot: char,
    pub ticks: u64,
    pub actions_executed: u64,
    pub last_action: String,
    pub in_combat_detected: bool,
    pub elapsed_secs: f64,
    pub stop_reason: Option<String>,
}

/// Result of a single [`CombatEngine::step_once`] invocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatTickResult {
    pub action: String,
    pub active_slot: char,
    pub in_combat_detected: bool,
}

struct RotationTimers {
    started_at: Instant,
    last_skill: Instant,
    last_liberation: Instant,
    last_echo: Instant,
    last_dodge: Instant,
    last_swap: Instant,
    last_in_combat: Instant,
    attack_count: u32,
    slot_idx: usize,
}

impl RotationTimers {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            started_at: now,
            last_skill: now - Duration::from_secs(10),
            last_liberation: now - Duration::from_secs(10),
            last_echo: now - Duration::from_secs(10),
            last_dodge: now,
            last_swap: now,
            last_in_combat: now,
            attack_count: 0,
            slot_idx: 0,
        }
    }
}

/// Thread-safe auto-combat controller supporting both background loops and single-step ticks.
pub struct CombatEngine {
    running: Arc<AtomicBool>,
    stats: Arc<Mutex<CombatStats>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Default for CombatEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CombatEngine {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            stats: Arc::new(Mutex::new(CombatStats::default())),
            worker: Mutex::new(None),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn status(&self) -> CombatStats {
        self.stats.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Starts background auto-combat loop. Stops any previous loop first.
    pub fn start(
        &self,
        source: Arc<dyn FrameSource>,
        sink: Arc<dyn InputSink>,
        pool: FramePool,
        templates: Arc<TemplateRegistry>,
        profile: CombatProfile,
        max_duration_secs: Option<u64>,
    ) {
        self.stop();

        let running = self.running.clone();
        let stats = self.stats.clone();
        running.store(true, Ordering::Release);

        // Pre-resolve optional combat UI templates once to keep the loop allocation-free.
        let lock_tmpl = templates
            .get_entries("boss_break_lock")
            .and_then(|e| e.first().cloned());

        {
            let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
            *st = CombatStats {
                running: true,
                profile: profile.name.clone(),
                active_slot: *profile.swap_slots.first().unwrap_or(&'1'),
                ticks: 0,
                actions_executed: 0,
                last_action: "started".into(),
                in_combat_detected: true,
                elapsed_secs: 0.0,
                stop_reason: None,
            };
        }

        let handle = thread::spawn(move || {
            let mut timers = RotationTimers::new();

            if profile.lock_on_on_start {
                let _ = sink.send_event(&InputEvent::MouseClick {
                    pos: NormPoint::new(0.5, 0.5),
                    button: MouseButton::Middle,
                    hold_ms: 40,
                });
            }

            let mut stop_reason = "stopped_by_user".to_string();

            while running.load(Ordering::Acquire) {
                if let Some(max_s) = max_duration_secs
                    && timers.started_at.elapsed() >= Duration::from_secs(max_s)
                {
                    stop_reason = "max_duration_reached".into();
                    break;
                }

                let tick = execute_tick(
                    source.as_ref(),
                    sink.as_ref(),
                    &pool,
                    templates.as_ref(),
                    lock_tmpl.as_ref(),
                    &profile,
                    &mut timers,
                );

                if tick.in_combat_detected {
                    timers.last_in_combat = Instant::now();
                } else if profile.stop_when_out_of_combat
                    && timers.last_in_combat.elapsed()
                        >= Duration::from_millis(profile.out_of_combat_grace_ms)
                {
                    stop_reason = "out_of_combat".into();
                    break;
                }

                {
                    let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
                    st.ticks += 1;
                    st.actions_executed += 1;
                    st.active_slot = tick.active_slot;
                    st.last_action = tick.action;
                    st.in_combat_detected = tick.in_combat_detected;
                    st.elapsed_secs = timers.started_at.elapsed().as_secs_f64();
                }

                thread::sleep(Duration::from_millis(profile.attack_interval_ms.max(40)));
            }

            running.store(false, Ordering::Release);
            let mut st = stats.lock().unwrap_or_else(|e| e.into_inner());
            st.running = false;
            st.elapsed_secs = timers.started_at.elapsed().as_secs_f64();
            st.stop_reason = Some(stop_reason);
        });

        *self.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    /// Stops background auto-combat loop and waits for worker exit.
    pub fn stop(&self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
    }

    /// Executes a single smart combat tick (useful for agent-in-the-loop control).
    pub fn step_once(
        &self,
        source: &dyn FrameSource,
        sink: &dyn InputSink,
        pool: &FramePool,
        templates: &TemplateRegistry,
        profile: &CombatProfile,
    ) -> CombatTickResult {
        let mut timers = RotationTimers::new();
        let lock_tmpl = templates
            .get_entries("boss_break_lock")
            .and_then(|e| e.first().cloned());
        execute_tick(
            source,
            sink,
            pool,
            templates,
            lock_tmpl.as_ref(),
            profile,
            &mut timers,
        )
    }
}

impl Drop for CombatEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn execute_tick(
    source: &dyn FrameSource,
    sink: &dyn InputSink,
    pool: &FramePool,
    templates: &TemplateRegistry,
    lock_tmpl: Option<&wuwa_vision::TemplateEntry>,
    profile: &CombatProfile,
    timers: &mut RotationTimers,
) -> CombatTickResult {
    let mut in_combat_detected = true;

    if let Ok(frame) = source.capture_frame(Some(pool)) {
        // Check skill HUD region activity (bottom-right skill icons).
        let hud_stats = sample_region_color(&frame, NormRect::new(0.75, 0.80, 0.22, 0.16));
        let mut template_hit = false;
        if let Some(entry) = lock_tmpl
            && let Ok(decoded) = templates.load_scaled_luma(entry, frame.width, frame.height)
            && find_template(
                &frame,
                &decoded,
                Some(NormRect::new(0.20, 0.02, 0.60, 0.20)),
                0.75,
            )
            .is_some()
        {
            template_hit = true;
        }
        in_combat_detected = template_hit || hud_stats.avg_luma > 18;
        pool.release(frame.data);
    }

    let now = Instant::now();
    let active_slot = *profile
        .swap_slots
        .get(timers.slot_idx % profile.swap_slots.len().max(1))
        .unwrap_or(&'1');

    let action = if now.duration_since(timers.last_liberation)
        >= Duration::from_millis(profile.liberation_interval_ms)
        && let Some(k) = KeyCode::parse(&profile.liberation_key)
    {
        timers.last_liberation = now;
        let _ = sink.send_event(&InputEvent::KeyPress {
            key: k,
            hold_ms: 45,
        });
        "resonance_liberation".to_string()
    } else if now.duration_since(timers.last_echo)
        >= Duration::from_millis(profile.echo_interval_ms)
        && let Some(k) = KeyCode::parse(&profile.echo_key)
    {
        timers.last_echo = now;
        let _ = sink.send_event(&InputEvent::KeyPress {
            key: k,
            hold_ms: 45,
        });
        "echo_skill".to_string()
    } else if now.duration_since(timers.last_skill)
        >= Duration::from_millis(profile.skill_interval_ms)
        && let Some(k) = KeyCode::parse(&profile.skill_key)
    {
        timers.last_skill = now;
        let _ = sink.send_event(&InputEvent::KeyPress {
            key: k,
            hold_ms: 45,
        });
        "resonance_skill".to_string()
    } else if profile.swap_slots.len() > 1
        && now.duration_since(timers.last_swap) >= Duration::from_millis(profile.swap_interval_ms)
    {
        timers.last_swap = now;
        timers.slot_idx = (timers.slot_idx + 1) % profile.swap_slots.len();
        let next_slot = profile.swap_slots[timers.slot_idx];
        let _ = sink.send_event(&InputEvent::KeyPress {
            key: KeyCode::Char(next_slot),
            hold_ms: 45,
        });
        format!("swap_character_{next_slot}")
    } else if now.duration_since(timers.last_dodge)
        >= Duration::from_millis(profile.dodge_interval_ms)
        && let Some(k) = KeyCode::parse(&profile.dodge_key)
    {
        timers.last_dodge = now;
        let _ = sink.send_event(&InputEvent::KeyPress {
            key: k,
            hold_ms: 40,
        });
        "dodge".to_string()
    } else {
        timers.attack_count += 1;
        let hold_ms = if profile.heavy_every_n_attacks > 0
            && timers
                .attack_count
                .is_multiple_of(profile.heavy_every_n_attacks)
        {
            profile.heavy_hold_ms
        } else {
            40
        };
        let _ = sink.send_event(&InputEvent::MouseClick {
            pos: NormPoint::new(0.5, 0.5),
            button: MouseButton::Left,
            hold_ms,
        });
        if hold_ms > 100 {
            "heavy_attack".to_string()
        } else {
            "basic_attack".to_string()
        }
    };

    CombatTickResult {
        action,
        active_slot,
        in_combat_detected,
    }
}
