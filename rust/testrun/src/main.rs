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
    run_until(jvm, clock, Some(constructor), None)?;
    for signature in ["init()V", "start()V"] {
        log::info!("Invoke MasaoConstruction.{signature}");
        let callback = jvm.invoke_instance(applet, signature, &[], true)?;
        run_until(jvm, clock, Some(callback), None)?;
    }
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
