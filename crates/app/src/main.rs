mod bench;
mod flow;
mod input_map;
mod latest_frame;
mod render;
mod session;

use clap::{Parser, ValueEnum};
use eframe::egui;
use latest_frame::LatestFrameSlot;
use remote_assist_protocol::KeyframeReason;
use remote_assist_transport::RelaySelection;
use session::{ActiveSession, ClientOptions, HostOptions};
use std::sync::Arc;

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Mode {
    Host,
    Client,
}

#[derive(Parser)]
#[command(about = "Share your desktop or connect using a private ticket")]
struct Options {
    #[arg(long)]
    mode: Option<Mode>,
    #[arg(long, default_value = "")]
    ticket: String,
    /// Custom relay, e.g. http://127.0.0.1:3340. Otherwise use public relays.
    #[arg(long, conflicts_with = "no_relay")]
    relay_url: Option<String>,
    #[arg(long)]
    no_relay: bool,
    /// Use a test pattern and mock input on the host
    #[arg(long)]
    synthetic: bool,
    /// Freeze the synthetic desktop after frame zero for VFR measurements.
    #[arg(long, requires = "synthetic")]
    static_pattern: bool,
    #[arg(long)]
    headless_loopback_bench: bool,
    #[arg(long,default_value_t=60,value_parser=clap::value_parser!(u32).range(5..=100000))]
    frames: u32,
    #[arg(long,default_value_t=1280,value_parser=clap::value_parser!(u32).range(64..=3840))]
    width: u32,
    #[arg(long,default_value_t=720,value_parser=clap::value_parser!(u32).range(64..=2160))]
    height: u32,
    #[arg(long,default_value_t=60,value_parser=clap::value_parser!(u16).range(1..=60))]
    fps: u16,
    #[arg(long,default_value_t=4000,value_parser=clap::value_parser!(u32).range(250..=50000))]
    bitrate_kbps: u32,
}

fn main() -> anyhow::Result<()> {
    let opts = Options::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let runtime = tokio::runtime::Runtime::new()?;
    if opts.headless_loopback_bench {
        let b = runtime.block_on(bench::run_headless_loopback_bench(bench::BenchOptions {
            width: opts.width,
            height: opts.height,
            frames: opts.frames,
            bitrate_kbps: opts.bitrate_kbps,
            relay_url: opts.relay_url,
        }))?;
        println!(
            "pure encode p50 {:.2} ms\n{} RTT {} ms | decoded {}/{} | {} bytes | stale {} | {:.2} FPS\ncapture+encode p50/p95 {:.2}/{:.2} ms | decode p50 {:.2} ms | E2E p50/p95/max {:.2}/{:.2}/{:.2} ms",
            b.pure_encode_p50_ms,
            b.path_label,
            b.quic_rtt_ms
                .map_or_else(|| "n/a".to_string(), |v| format!("{v:.2}")),
            b.frames_decoded,
            b.frames_sent,
            b.total_bytes,
            b.transport_dropped_stale,
            b.avg_fps,
            b.encode_p50_ms,
            b.encode_p95_ms,
            b.decode_p50_ms,
            b.e2e_p50_ms,
            b.e2e_p95_ms,
            b.e2e_max_ms
        );
        anyhow::ensure!(b.frames_decoded > 0, "no decoded frames");
        return Ok(());
    }
    let mut native = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    native.wgpu_options.surface = eframe::SurfaceConfig {
        present_mode: eframe::wgpu::PresentMode::AutoNoVsync,
        ..eframe::SurfaceConfig::LOW_LATENCY
    };
    let handle = runtime.handle().clone();
    eframe::run_native(
        "Remote Assist",
        native,
        Box::new(move |cc| {
            let mut app = Desktop {
                handle,
                opts,
                session: None,
                latest: Default::default(),
                video: None,
                render: Default::default(),
                input: Default::default(),
            };
            if let Some(mode) = app.opts.mode
                && (mode == Mode::Host || !app.opts.ticket.is_empty())
            {
                app.start(mode, &cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

struct Desktop {
    handle: tokio::runtime::Handle,
    opts: Options,
    session: Option<ActiveSession>,
    latest: LatestFrameSlot,
    video: Option<render::Video>,
    render: RenderStats,
    input: input_map::RemoteInput,
}

#[derive(Default)]
struct RenderStats {
    start: Option<std::time::Instant>,
    count: u32,
    fps: f32,
    ms: f32,
}
impl RenderStats {
    fn tick(&mut self) {
        let start = self.start.get_or_insert_with(std::time::Instant::now);
        if start.elapsed().as_millis() >= 500 {
            self.fps = self.count as f32 / start.elapsed().as_secs_f32();
            *self.start.as_mut().unwrap() = std::time::Instant::now();
            self.count = 0;
        }
    }
}

impl Desktop {
    fn start(&mut self, mode: Mode, ctx: &egui::Context) {
        let ctx = ctx.clone();
        let repaint = Arc::new(move || ctx.request_repaint());
        let o = &self.opts;
        let relay = if o.no_relay {
            RelaySelection::Disabled
        } else if let Some(url) = o
            .relay_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            RelaySelection::Custom(vec![url.into()])
        } else {
            RelaySelection::DefaultPublic
        };
        self.render = Default::default();
        self.latest = LatestFrameSlot::new();
        self.session = Some(match mode {
            Mode::Host => session::start_host_session(
                &self.handle,
                HostOptions {
                    relay,
                    force_synthetic: o.synthetic,
                    static_pattern: o.static_pattern,
                    synthetic_width: o.width,
                    synthetic_height: o.height,
                    target_fps: o.fps,
                    bitrate_kbps: o.bitrate_kbps,
                },
                repaint,
            ),
            Mode::Client => session::start_client_session(
                &self.handle,
                ClientOptions {
                    relay,
                    ticket: o.ticket.clone(),
                },
                self.latest.clone(),
                repaint,
            ),
        });
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let Some(active) = &self.session else {
            ui.heading("Remote Assist");
            ui.separator();
            ui.label("Relay URL (empty for public relays)");
            ui.text_edit_singleline(self.opts.relay_url.get_or_insert_default());
            ui.checkbox(&mut self.opts.no_relay, "Direct connections only");
            ui.separator();
            ui.heading("Share this screen");
            ui.label(
                "Anyone with the ticket can view and control your desktop until you disconnect.",
            );
            ui.checkbox(&mut self.opts.synthetic, "Test pattern with input disabled");
            if ui.button("Share screen").clicked() {
                self.start(Mode::Host, ui.ctx());
                return;
            }
            ui.separator();
            ui.heading("Control another screen");
            ui.label("Paste a ticket from a trusted host");
            ui.text_edit_singleline(&mut self.opts.ticket);
            if ui.button("Connect").clicked() {
                self.start(Mode::Client, ui.ctx());
            }
            return;
        };
        let t = active.snapshot();
        let disconnect = ui
            .horizontal_wrapped(|ui| {
                let exit = ui.button("Disconnect").clicked();
                ui.strong(t.state.to_string());
                if t.state == session::ConnectionState::Connected {
                    self.render.tick();
                    let rtt = t
                        .rtt_ms
                        .map_or_else(|| "n/a".into(), |x| format!("{x:.1} ms"));
                    let role = if t.ticket.is_some() { "TX" } else { "RX" };
                    ui.label(format!("{} RTT {rtt}", t.path_kind));
                    ui.label(format!("{role} {:.1} fps  {:.0} kbps", t.fps, t.kbps));
                    ui.label(format!(
                        "{}×{} {} {}",
                        t.width, t.height, t.codec, t.pixel_format
                    ));
                    ui.label(format!(
                        "enc {:.1} ms  stale {}",
                        t.encode_ms, t.dropped_stale_frames
                    ));
                    if t.ticket.is_none() {
                        ui.label(format!(
                            "dec {:.1} ms  render {:.1} fps",
                            t.decode_ms, self.render.fps
                        ));
                        ui.label(format!("upload+submit {:.2} ms", self.render.ms));
                        ui.label(format!(
                            "skipped {}  overwritten {}",
                            t.skipped,
                            self.latest.overwritten_count()
                        ));
                    }
                    for (id, label) in &t.displays {
                        if ui.selectable_label(t.selected == *id, label).clicked()
                            && t.ticket.is_none()
                            && *id != t.selected
                        {
                            active.send_input(
                                remote_assist_protocol::InputEvent::ReleaseAllModifiers,
                            );
                            active.select_display(*id);
                        }
                    }
                    if t.ticket.is_none() && ui.button("Request Keyframe").clicked() {
                        active.request_keyframe(KeyframeReason::Manual);
                    }
                }
                exit
            })
            .inner;
        ui.separator();
        if disconnect || t.state == session::ConnectionState::Idle {
            self.session = None;
            self.video = None;
            self.input = Default::default();
            return;
        }
        if let Some(ticket) = t.ticket {
            ui.heading("Private connection ticket");
            ui.label("Only share with someone you trust. Disconnect to revoke access.");
            if ui.button("Copy Ticket").clicked() {
                ui.ctx().copy_text(ticket.clone())
            }
            ui.monospace(ticket);
        } else if let Some(state) = frame.wgpu_render_state() {
            let now = std::time::Instant::now();
            let mut fresh = false;
            if let Some((_, f)) = self.latest.take_latest() {
                fresh = true;
                render::Video::upload(&mut self.video, state, &f);
            }
            if let Some(video) = &self.video {
                let rect = video.paint(ui);
                if fresh {
                    self.render.count += 1;
                    self.render.ms = now.elapsed().as_secs_f32() * 1000.;
                }
                ui.ctx().input(|i| self.input.forward(i, rect, active));
            }
        }
    }
}
