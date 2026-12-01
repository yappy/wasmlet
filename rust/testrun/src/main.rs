use std::time::{Duration, Instant};
use vm::jvm::{self, JVM, RunStatus, ThreadId};

#[path = "../../fixtures/class_files.rs"]
mod res;

const MASAO_RUN_DURATION: Duration = Duration::from_secs(5);

fn run_until(
    vm: &mut JVM,
    clock: Instant,
    entry: Option<ThreadId>,
    time_limit: Option<Duration>,
) -> anyhow::Result<()> {
    let now = || clock.elapsed();
    loop {
        if time_limit.is_some_and(|limit| now() >= limit) {
            println!("testrun time limit reached");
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

fn run_masao(jvm: &mut JVM) -> anyhow::Result<()> {
    jvm::stdlib_load_headless_awt(jvm, 512, 320, |message| println!("[AWT] {message}"));
    for bin in res::MC_CLASS_FILES {
        jvm.load_class(bin)?;
    }
    for (name, value) in [
        ("filename_pattern", "pattern.gif"),
        ("filename_title", "title.gif"),
        ("filename_ending", "ending.gif"),
        ("filename_gameover", "gameover.gif"),
    ] {
        jvm.set_applet_parameter(name, value);
    }

    let clock = Instant::now();
    println!("Invoke MasaoConstruction.<init>()");
    let (applet, constructor) = jvm.construct("MasaoConstruction", "()V", &[])?;
    run_until(jvm, clock, Some(constructor), None)?;
    for signature in ["init()V", "start()V"] {
        println!("Invoke MasaoConstruction.{signature}");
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
        println!("{}", vm.get_string(args[0])?);
        Ok(())
    });
    let class = jvm.get_class("Hello")?;
    let method = class.get_method("main([Ljava/lang/String;)V")?;
    let args = jvm.string_array(args)?;
    println!("Invoke Hello.main(String[] args)");
    jvm.invoke_static(class, method, &[args], false)?;
    run_until(jvm, Instant::now(), None, None)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut jvm = JVM::new();
    jvm::stdlib_load_core(&mut jvm);

    match args.as_slice() {
        [] => run_masao(&mut jvm),
        [flag, args @ ..] if flag == "--hello" => run_hello(&mut jvm, args),
        _ => anyhow::bail!("usage: testrun [--hello [args...]]"),
    }
}
