use vm::jvm::{self, RunStatus};

#[path = "../../fixtures/class_files.rs"]
mod res;

#[allow(dead_code)]
fn test_dump_method(vm: &jvm::JVM, cls: &str, method: &str) -> anyhow::Result<()> {
    let main_class = vm.get_class(cls)?;
    let method = main_class.get_method(method)?;
    println!("{method:?}");

    let code = match &method.method_body {
        jvm::MethodBody::None => {
            println!("no code");
            return Ok(());
        }
        jvm::MethodBody::Native(_func) => {
            println!("native call");
            return Ok(());
        }
        jvm::MethodBody::Java(code) => &code.code,
    };

    let mut pc: &[u8] = code;
    let mut ind = 0;
    while !pc.is_empty() {
        let (op, len) = jvm::next_op(pc)?;
        println!("[{ind:02}] {op:?}");
        ind += 1;
        pc = &pc[len..];
    }

    Ok(())
}

fn run_main(vm: &mut jvm::JVM, cls: &str, args: &[String]) -> anyhow::Result<()> {
    let main_class = vm.get_class(cls)?;
    let method = main_class.get_method("main([Ljava/lang/String;)V")?;
    println!("Invoke {cls}.main(String[] args)");

    let args = vm.string_array(args)?;
    vm.invoke_static(main_class, method, &[args], false)?;
    #[cfg(not(target_arch = "wasm32"))]
    let start = std::time::Instant::now();
    #[cfg(not(target_arch = "wasm32"))]
    let now = || start.elapsed();
    #[cfg(target_arch = "wasm32")]
    let now = || std::time::Duration::ZERO;
    loop {
        match vm.tick(now, 10_000) {
            RunStatus::Ready => {}
            RunStatus::WaitingUntil(deadline) => {
                #[cfg(not(target_arch = "wasm32"))]
                std::thread::sleep(deadline.saturating_sub(now()));
                #[cfg(target_arch = "wasm32")]
                anyhow::bail!(
                    "Java thread is waiting until {deadline:?}; a host timer is required"
                );
            }
            RunStatus::Blocked => {
                anyhow::bail!("all Java threads are blocked on class initialization")
            }
            RunStatus::Idle => return Ok(()),
            RunStatus::Finished(thread, result) => {
                result.map_err(|error| error.context(format!("Java thread {thread:?} failed")))?;
            }
        }
    }
}

fn main() -> anyhow::Result<()> {
    let mut jvm = jvm::JVM::new();
    jvm::stdlib_load_core(&mut jvm);

    for bin in res::MC_CLASS_FILES {
        jvm.load_class(bin)?;
    }
    for bin in res::SAMPLE_CLASS_FILES {
        jvm.load_class(bin)?;
    }

    //test_dump_method(&jvm, "MasaoConstruction", "<init>()V")?;
    //test_dump_method(&jvm, "Hello", "main([Ljava/lang/String;)V")?;

    jvm.bind_native("Hello", "println(Ljava/lang/String;)V", |vm, args| {
        println!("{}", vm.get_string(args[0])?);
        Ok(())
    });
    let args: Vec<String> = std::env::args().skip(1).collect();
    run_main(&mut jvm, "Hello", &args)?;

    Ok(())
}
