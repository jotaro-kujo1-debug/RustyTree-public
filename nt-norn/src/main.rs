use rustytree_nt_norn::commands::{parse_command, Command};
use rustytree_nt_norn::genetics::Genome;
use rustytree_nt_norn::healer::{plan_for, run_plan, RepairPolicy};
use rustytree_nt_norn::storage;
use rustytree_nt_norn::telemetry::TelemetrySampler;
use rustytree_nt_norn::vsock_probe::{probe_vsock, VsockConfig};
use rustytree_nt_norn::{Action, Brain, Chemical, Telemetry};

fn main() {
    // Real host/pod snapshot (honest None/0 when no pod is running).
    let snap = TelemetrySampler::default().sample();
    println!(
        "TELEMETRY: vsock={} kvm={} frame_seq={:?} fps={:.1} viewers={} guest_rss_mb={:?} mem_available_mb={:?}",
        snap.vsock_exists, snap.kvm_exists, snap.frame_sequence, snap.fps,
        snap.nt_viewer_count, snap.guest_rss_mb, snap.mem_available_mb
    );
    let mut brain = Brain::new(0x5254_4E4F_524E); // "RTNORN"
    // Scripted telemetry arc: healthy -> hurting -> rewarded heal -> healthy.
    let arc = [
        ("healthy", Telemetry { fps: 60.0, vsock_latency_us: 800, hwnd_count: 3, guest_rss_mb: 1024, dropped_frames: 0 }),
        ("hurting", Telemetry { fps: 1.0, vsock_latency_us: 60_000, hwnd_count: 3, guest_rss_mb: 2048, dropped_frames: 20 }),
        ("healing", Telemetry { fps: 30.0, vsock_latency_us: 4_000, hwnd_count: 3, guest_rss_mb: 1536, dropped_frames: 0 }),
        ("healthy", Telemetry { fps: 60.0, vsock_latency_us: 700, hwnd_count: 4, guest_rss_mb: 1024, dropped_frames: 0 }),
    ];
    for (label, t) in arc {
        brain.inject_telemetry(&t);
        let action = brain.tick();
        println!(
            "NORN {label}: action={} pain={:.2} reward={:.2} speak=\"{}\"",
            action.name(),
            brain.chemical(Chemical::Pain),
            brain.chemical(Chemical::Reward),
            brain.speak()
        );
        if label == "healing" {
            brain.reward();
            println!("NORN feedback: rewarded {}, weight={:.2}", action.name(), brain.action_weight(action));
        }
    }
    println!("NORN: PASS ticks={}", brain.tick_count);
    // Genetics: breed this brain's genome with a fresh one,
    // mutate offspring (clamped), hex export/import roundtrip.
    let parent_a = Genome::from_brain(&brain, 1);
    let parent_b = Genome::from_brain(&Brain::new(0xBEEF), 1);
    let child = Genome::breed(&parent_a, &parent_b, 42, 0.8);
    let hex = child.export_hex();
    let back = Genome::import_hex(&hex).expect("genome hex roundtrip");
    assert_eq!(back.generation, child.generation);
    assert_eq!(back.genes.len(), child.genes.len());
    println!(
        "GENETICS: PASS generation={} genes={} hex_bytes={} hex={}",
        child.generation,
        child.genes.len(),
        hex.len() / 2,
        &hex[..hex.len().min(64)]
    );
    // Vsock probe: honest result, alive only on a real PONG.
    let probe = probe_vsock(&VsockConfig::default());
    println!(
        "VSOCK: alive={} rtt_us={:?} hwnd={:?} device={} error={:?}",
        probe.alive, probe.rtt_us, probe.hwnd_count, probe.device_exists, probe.error
    );
    // Healer: dry-run default, nothing executes.
    let report = run_plan(plan_for(Action::Heal), RepairPolicy::default());
    println!(
        "HEALER: subsystem={} steps={} executed={} (dry-run default)",
        report.plan.subsystem,
        report.plan.steps.len(),
        report.executed_any()
    );
    assert!(!report.executed_any());
    // Commands parser.
    assert_eq!(parse_command("oliver push gpu"), Some(Command::PushGpu));
    assert_eq!(parse_command("oliver sleep"), Some(Command::Sleep));
    println!("COMMANDS: PASS");
    // Storage: save/load roundtrip in temp, path resolution.
    let path = std::env::temp_dir().join("rustytree-nt-norn-demo").join(storage::FILE_NAME);
    storage::save(&path, &brain, &child).expect("storage save");
    let (back, genome_back) = storage::load(&path).expect("storage load");
    assert_eq!(back.tick_count, brain.tick_count);
    assert_eq!(genome_back.generation, child.generation);
    println!(
        "STORAGE: PASS path={} resolved={}",
        path.display(),
        storage::resolve_path().display()
    );
}
