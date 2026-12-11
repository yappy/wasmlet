use clap::Parser;
use std::time::{Duration, Instant};
use vm::jvm::{self, JVM, RunStatus, ThreadId};

mod console_awt;

#[path = "../../fixtures/applet_parameters.rs"]
mod applet_parameters;
#[path = "../../fixtures/class_files.rs"]
mod res;

const MASAO_RUN_DURATION: Duration = Duration::from_secs(5);

/// Run the original MasaoConstruction applet or the Hello sample.
#[derive(Parser)]
#[command(version = vm::GIT_VERSION)]
struct Args {
    /// Select an MC2 game by number.
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = 1,
        value_parser = clap::value_parser!(u8).range(1..=applet_parameters::MC2_GAME_COUNT as i64),
        conflicts_with = "hello"
    )]
    game: u8,

    /// Run Hello with the remaining arguments.
    #[arg(long, value_name = "ARGS", num_args = 0.., allow_hyphen_values = true)]
    hello: Option<Vec<String>>,
}

fn run_until(
    vm: &mut JVM,
    clock: Instant,
    entry: Option<ThreadId>,
    time_limit: Option<Duration>,
) -> anyhow::Result<()> {
    let now = || clock.elapsed();
    loop {
        if time_limit.is_some_and(|limit| now() >= limit) {
            log::info!("testrun time limit reached");
            return Ok(());
        }
        match vm.tick(now, 10_000) {
            RunStatus::Ready => {}
            RunStatus::WaitingUntil(deadline) => {
                let wake_at = time_limit.map_or(deadline, |limit| limit.min(deadline));
                std::thread::sleep(wake_at.saturating_sub(now()));
            }
            RunStatus::Blocked => {
                anyhow::bail!("all Java threads are blocked on class initialization")
            }
            RunStatus::Idle => {
                anyhow::ensure!(entry.is_none(), "Java callback did not finish");
                return Ok(());
            }
            RunStatus::Finished(thread, result) => {
                result.map_err(|error| error.context(format!("Java thread {thread:?} failed")))?;
                if entry == Some(thread) {
                    return Ok(());
                }
            }
        }
    }
}

fn run_masao(jvm: &mut JVM, game: usize) -> anyhow::Result<()> {
    let parameters = applet_parameters::load_mc2(game)?;
    jvm::load_awt(jvm, console_awt::ConsoleAwt)?;
    for bin in res::MC_CLASS_FILES {
        jvm.load_class(bin)?;
    }
    for (name, value) in &parameters {
        jvm.set_applet_parameter(name, value);
    }

    let clock = Instant::now();
    log::info!("Invoke MasaoConstruction.<init>()");
    let (applet, constructor) = jvm.construct("MasaoConstruction", "()V", &[])?;
    jvm.retain_reference(applet)?;
    run_until(jvm, clock, Some(constructor), None)?;
    for signature in ["init()V", "start()V"] {
        log::info!("Invoke MasaoConstruction.{signature}");
        let callback = jvm.invoke_instance(applet, signature, &[], true)?;
        run_until(jvm, clock, Some(callback), None)?;
    }
    jvm.release_reference(applet);
    run_until(jvm, clock, None, Some(clock.elapsed() + MASAO_RUN_DURATION))
}

fn run_hello(jvm: &mut JVM, args: &[String]) -> anyhow::Result<()> {
    for bin in res::SAMPLE_CLASS_FILES {
        jvm.load_class(bin)?;
    }
    jvm.bind_native("Hello", "println(Ljava/lang/String;)V", |vm, args| {
        let message = vm.get_string(args[0])?;
        log::info!(target: "Hello", "{message}");
        Ok(())
    });
    let class = jvm.get_class("Hello")?;
    let method = class.get_method("main([Ljava/lang/String;)V")?;
    let args = jvm.string_array(args)?;
    log::info!("Invoke Hello.main(String[] args)");
    jvm.invoke_static(class, method, &[args], false)?;
    run_until(jvm, Instant::now(), None, None)
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    simple_logger::SimpleLogger::new()
        .with_level(log::LevelFilter::Info)
        .env()
        .init()?;
    let mut jvm = JVM::new();
    jvm::stdlib_load_core(&mut jvm);

    match args.hello {
        Some(hello_args) => run_hello(&mut jvm, &hello_args),
        None => run_masao(&mut jvm, usize::from(args.game)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};
    use vm::jvm::{AwtEvent, AwtHost, AwtListener, AwtObject, AwtRect, AwtSize};

    #[derive(Clone, Default)]
    struct AppletDisplay {
        repaints: Rc<Cell<usize>>,
        mouse: Rc<Cell<Option<u32>>>,
        keyboard: Rc<Cell<Option<u32>>>,
        score_drawn: Rc<Cell<bool>>,
        horizontal_scrolls: Rc<Cell<usize>>,
    }

    impl AwtHost for AppletDisplay {
        fn component_size(&mut self, _: AwtObject) -> anyhow::Result<AwtSize> {
            Ok(AwtSize {
                width: 512,
                height: 320,
            })
        }

        fn document_base(&mut self, _: AwtObject) -> anyhow::Result<Option<String>> {
            Ok(Some("file:///".to_owned()))
        }

        fn draw_image(
            &mut self,
            _: AwtObject,
            image: Option<AwtObject>,
            _: i32,
            _: i32,
        ) -> anyhow::Result<bool> {
            Ok(image.is_some())
        }

        fn event(&mut self, event: AwtEvent<'_>) -> anyhow::Result<()> {
            match event {
                AwtEvent::Repaint { .. } => self.repaints.set(self.repaints.get() + 1),
                AwtEvent::AddListener { kind, listener, .. } => match kind {
                    AwtListener::Mouse => self.mouse.set(Some(listener.id())),
                    AwtListener::Key => self.keyboard.set(Some(listener.id())),
                },
                AwtEvent::CopyArea {
                    source,
                    dx: -32,
                    dy: 0,
                    ..
                } => {
                    assert_eq!(source.x, 64);
                    assert_eq!(source.y, 32);
                    assert_eq!(
                        source.size,
                        AwtSize {
                            width: 544,
                            height: 352
                        }
                    );
                    self.horizontal_scrolls
                        .set(self.horizontal_scrolls.get() + 1);
                }
                AwtEvent::DrawString {
                    text,
                    font_name,
                    style,
                    size,
                    ..
                } if text.contains("SCORE") => {
                    assert_eq!((font_name, style, size), ("Dialog", 1, 14));
                    self.score_drawn.set(true);
                }
                _ => {}
            }
            Ok(())
        }

        fn grab_pixels(&mut self, _: AwtObject, rect: AwtRect) -> anyhow::Result<Option<Vec<u32>>> {
            Ok(Some(vec![0; rect.size.pixel_count()?]))
        }
    }

    #[test]
    fn starts_the_original_game_and_scrolls_during_a_dash_jump() -> anyhow::Result<()> {
        let mut vm = JVM::new();
        jvm::stdlib_load_core(&mut vm);
        let display = AppletDisplay::default();
        jvm::load_awt(&mut vm, display.clone())?;
        for bytes in res::MC_CLASS_FILES {
            vm.load_class(bytes)?;
        }
        for (name, value) in applet_parameters::load_mc2(1)? {
            vm.set_applet_parameter(&name, &value);
        }
        let clock = Instant::now();
        let (applet, constructor) = vm.construct("MasaoConstruction", "()V", &[])?;
        vm.retain_reference(applet)?;
        run_until(&mut vm, clock, Some(constructor), None)?;
        for signature in ["init()V", "start()V"] {
            let callback = vm.invoke_instance(applet, signature, &[], true)?;
            run_until(&mut vm, clock, Some(callback), None)?;
        }

        let mut now = clock.elapsed();
        let mut last_frame = 0;
        for _ in 0..20_000 {
            match vm.tick(|| now, 10_000) {
                RunStatus::Ready => {}
                RunStatus::WaitingUntil(deadline) => now = deadline,
                RunStatus::Finished(_, result) => {
                    result?;
                }
                status => anyhow::bail!("unexpected scheduler status: {status:?}"),
            }
            let frame = display.repaints.get();
            if frame == last_frame {
                continue;
            }
            last_frame = frame;
            match frame {
                3 | 4 => {
                    let listener = display
                        .mouse
                        .get()
                        .expect("mouse listener must be registered");
                    vm.queue_awt_mouse_event(listener, frame == 3, 100, 40)?;
                }
                48 | 49 | 50 | 55 | 60 | 73 => {
                    let keyboard = display
                        .keyboard
                        .get()
                        .expect("key listener must be registered");
                    let (pressed, code, ch) = match frame {
                        55 | 60 => (frame == 55, 32, u16::from(b' ')),
                        _ => (matches!(frame, 48 | 50), 39, 0xffff),
                    };
                    vm.queue_awt_key_event(keyboard, pressed, code, ch)?;
                }
                100 => {
                    assert!(display.score_drawn.get(), "the game never drew its score");
                    assert!(
                        display.horizontal_scrolls.get() > 1,
                        "the map did not scroll to the right"
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
        anyhow::bail!("game did not repaint 100 times");
    }
}
