use super::*;

mod awt;

pub(super) use awt::Binding as AwtBinding;
pub use awt::{
    AwtEvent, AwtHost, AwtImageSource, AwtListener, AwtObject, AwtRect, AwtSize, load_awt,
};

const OBJECT: &str = "java/lang/Object";
const APPLET: &str = "java/applet/Applet";
const COMPONENT: &str = "java/awt/Component";
const THREAD: &str = "java/lang/Thread";
const INTEGER: &str = "java/lang/Integer";

pub fn load_core(jvm: &mut JVM) {
    load_empty_constructor(jvm, OBJECT, None);
    load_exceptions(jvm);
    load_string(jvm);
    load_component(jvm);
    load_applet(jvm);
    load_thread(jvm);
    load_integer(jvm);
    load_math(jvm);
    load_print_stream(jvm);
    load_string_buffer(jvm);
    load_random(jvm);

    let out = field(
        acc_field::PUBLIC | acc_field::STATIC,
        "out",
        "Ljava/io/PrintStream;",
    );
    load_class(
        jvm,
        "java/lang/System",
        Some(OBJECT),
        [out],
        [native_method(acc_method::STATIC, "<clinit>", "()V")],
    );
    jvm.bind_native("java/lang/System", "<clinit>()V", |vm, _| {
        let stream = vm.new_instance(vm.get_class("java/io/PrintStream")?)?;
        vm.static_field_slots("java/lang/System", "outLjava/io/PrintStream;")?[0] = stream;
        Ok(())
    });
}

fn load_class(
    jvm: &mut JVM,
    name: &str,
    superclass: Option<&str>,
    fields: impl IntoIterator<Item = Rc<FieldInfo>>,
    methods: impl IntoIterator<Item = Rc<MethodInfo>>,
) {
    jvm.load_native_class(parse::define_native_class(
        name,
        superclass,
        fields
            .into_iter()
            .map(|field| (field.name_desc.clone(), field))
            .collect(),
        methods
            .into_iter()
            .map(|method| (method.name_desc.clone(), method))
            .collect(),
    ));
}

fn load_empty_constructor(jvm: &mut JVM, class: &str, superclass: Option<&str>) {
    load_class(
        jvm,
        class,
        superclass,
        [],
        [native_method(0, "<init>", "()V")],
    );
    jvm.bind_native(class, "<init>()V", |_, _| Ok(()));
}

fn load_component(jvm: &mut JVM) {
    load_class(
        jvm,
        COMPONENT,
        Some(OBJECT),
        [],
        [
            native_method(0, "addKeyListener", "(Ljava/awt/event/KeyListener;)V"),
            native_method(0, "addMouseListener", "(Ljava/awt/event/MouseListener;)V"),
            native_method(0, "getSize", "()Ljava/awt/Dimension;"),
            native_method(0, "createImage", "(II)Ljava/awt/Image;"),
            native_method(
                0,
                "createImage",
                "(Ljava/awt/image/ImageProducer;)Ljava/awt/Image;",
            ),
            native_method(0, "repaint", "()V"),
        ],
    );
}

fn load_applet(jvm: &mut JVM) {
    let signature = "(Ljava/lang/String;)Ljava/lang/String;";
    load_class(
        jvm,
        APPLET,
        Some(COMPONENT),
        [],
        [
            native_method(0, "<init>", "()V"),
            native_method(0, "getParameter", signature),
            native_method(0, "getDocumentBase", "()Ljava/net/URL;"),
            native_method(0, "getAppletContext", "()Ljava/applet/AppletContext;"),
            native_method(
                0,
                "getImage",
                "(Ljava/net/URL;Ljava/lang/String;)Ljava/awt/Image;",
            ),
        ],
    );
    jvm.bind_native(APPLET, "<init>()V", |_, _| Ok(()));
    jvm.bind_native_return(APPLET, &format!("getParameter{signature}"), |vm, args| {
        let name = vm.get_string(args[1])?;
        let value = vm.applet_parameters.get(name).cloned();
        let reference = value
            .map(|text| vm.intern_string(text))
            .transpose()?
            .unwrap_or(0);
        Ok(JavaReturn::One(reference))
    });
}

fn load_string(jvm: &mut JVM) {
    const STRING: &str = "java/lang/String";
    load_class(
        jvm,
        STRING,
        Some(OBJECT),
        [],
        [
            native_method(0, "<init>", "()V"),
            native_method(0, "length", "()I"),
            native_method(0, "charAt", "(I)C"),
        ],
    );
    jvm.bind_native(STRING, "<init>()V", |_, _| Ok(()));
    jvm.bind_native_return(STRING, "length()I", |vm, args| {
        Ok(JavaReturn::One(u32::try_from(
            vm.get_string(args[0])?.encode_utf16().count(),
        )?))
    });
    jvm.bind_native_return(STRING, "charAt(I)C", |vm, args| {
        let unit = vm.get_string(args[0])?.encode_utf16().nth(args[1] as usize);
        unit.map(|unit| JavaReturn::One(u32::from(unit)))
            .ok_or_else(|| vm.new_java_exception("java/lang/StringIndexOutOfBoundsException"))
    });
}

fn load_math(jvm: &mut JVM) {
    const MATH: &str = "java/lang/Math";
    load_class(
        jvm,
        MATH,
        Some(OBJECT),
        [],
        [
            native_method(acc_method::STATIC, "abs", "(I)I"),
            native_method(acc_method::STATIC, "sqrt", "(D)D"),
            native_method(acc_method::STATIC, "sin", "(D)D"),
            native_method(acc_method::STATIC, "cos", "(D)D"),
        ],
    );
    jvm.bind_native_return(MATH, "abs(I)I", |_, args| {
        Ok(JavaReturn::One((args[0] as i32).wrapping_abs() as u32))
    });
    jvm.bind_native_return(MATH, "sqrt(D)D", |_, args| {
        let bits = u64::from(args[0]) | (u64::from(args[1]) << 32);
        let result = f64::from_bits(bits).sqrt().to_bits();
        Ok(JavaReturn::Two([result as u32, (result >> 32) as u32]))
    });
    for (method, operation) in [
        ("sin(D)D", f64::sin as fn(f64) -> f64),
        ("cos(D)D", f64::cos as fn(f64) -> f64),
    ] {
        jvm.bind_native_return(MATH, method, move |_, args| {
            let bits = u64::from(args[0]) | (u64::from(args[1]) << 32);
            let result = operation(f64::from_bits(bits)).to_bits();
            Ok(JavaReturn::Two([result as u32, (result >> 32) as u32]))
        });
    }
}

fn load_print_stream(jvm: &mut JVM) {
    const PRINT_STREAM: &str = "java/io/PrintStream";
    load_class(
        jvm,
        PRINT_STREAM,
        Some(OBJECT),
        [],
        [native_method(0, "println", "(Ljava/lang/String;)V")],
    );
    jvm.bind_native(PRINT_STREAM, "println(Ljava/lang/String;)V", |vm, args| {
        let text = if args[1] == 0 {
            "null"
        } else {
            vm.get_string(args[1])?
        };
        log::info!("{text}");
        Ok(())
    });
}

fn load_string_buffer(jvm: &mut JVM) {
    const BUFFER: &str = "java/lang/StringBuffer";
    let value = field(acc_field::PRIVATE, "value", "Ljava/lang/String;");
    let value_key = (Rc::new(BUFFER.into()), value.name_desc.clone());
    let append_string = "(Ljava/lang/String;)Ljava/lang/StringBuffer;";
    let append_int = "(I)Ljava/lang/StringBuffer;";
    load_class(
        jvm,
        BUFFER,
        Some(OBJECT),
        [value],
        [
            native_method(0, "<init>", "()V"),
            native_method(0, "append", append_string),
            native_method(0, "append", append_int),
            native_method(0, "toString", "()Ljava/lang/String;"),
        ],
    );
    jvm.bind_native(BUFFER, "<init>()V", |_, _| Ok(()));
    for (descriptor, is_int) in [(append_string, false), (append_int, true)] {
        let key = value_key.clone();
        jvm.bind_native_return(BUFFER, &format!("append{descriptor}"), move |vm, args| {
            let buffer = args[0];
            let reference = vm.instance_field_slots(buffer, &key)?[0];
            let mut text = if reference == 0 {
                String::new()
            } else {
                vm.get_string(reference)?.to_owned()
            };
            if is_int {
                use std::fmt::Write;
                write!(&mut text, "{}", args[1] as i32)?;
            } else if args[1] == 0 {
                text.push_str("null");
            } else {
                text.push_str(vm.get_string(args[1])?);
            }
            let new_value = vm.new_string(text)?;
            vm.instance_field_slots(buffer, &key)?[0] = new_value;
            Ok(JavaReturn::One(buffer))
        });
    }
    jvm.bind_native_return(BUFFER, "toString()Ljava/lang/String;", move |vm, args| {
        let reference = vm.instance_field_slots(args[0], &value_key)?[0];
        let text = if reference == 0 {
            ""
        } else {
            vm.get_string(reference)?
        };
        Ok(JavaReturn::One(vm.new_string(text.to_owned())?))
    });
}

fn load_random(jvm: &mut JVM) {
    const RANDOM: &str = "java/util/Random";
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;
    let seed = field(acc_field::PRIVATE, "seed", "J");
    let key = (Rc::new(RANDOM.into()), seed.name_desc.clone());
    load_class(
        jvm,
        RANDOM,
        Some(OBJECT),
        [seed],
        [
            native_method(0, "<init>", "()V"),
            native_method(0, "nextInt", "()I"),
        ],
    );
    let seed_key = key.clone();
    jvm.bind_native(RANDOM, "<init>()V", move |vm, args| {
        // Distinct heap references give new instances reproducible seeds without a host clock.
        let seed = u64::from(args[0]) ^ MULTIPLIER;
        *vm.instance_field_slots(args[0], &seed_key)? = [seed as u32, (seed >> 32) as u32];
        Ok(())
    });
    jvm.bind_native_return(RANDOM, "nextInt()I", move |vm, args| {
        let slots = vm.instance_field_slots(args[0], &key)?;
        let seed = u64::from(slots[0]) | u64::from(slots[1]) << 32;
        let seed = seed.wrapping_mul(MULTIPLIER).wrapping_add(11) & MASK;
        *slots = [seed as u32, (seed >> 32) as u32];
        Ok(JavaReturn::One((seed >> 16) as u32))
    });
}

fn load_thread(jvm: &mut JVM) {
    let target = field(acc_field::PRIVATE, "target", "Ljava/lang/Runnable;");
    let started = field(acc_field::PRIVATE, "started", "Z");
    let class = Rc::new(THREAD.into());
    let target_key = (Rc::clone(&class), target.name_desc.clone());
    let started_key = (class, started.name_desc.clone());
    load_class(
        jvm,
        THREAD,
        Some(OBJECT),
        [target, started],
        [
            native_method(0, "<init>", "(Ljava/lang/Runnable;)V"),
            native_method(0, "start", "()V"),
            native_method(acc_method::STATIC, "sleep", "(J)V"),
        ],
    );

    let constructor_target_key = target_key.clone();
    jvm.bind_native(THREAD, "<init>(Ljava/lang/Runnable;)V", move |vm, args| {
        vm.instance_field_slots(args[0], &constructor_target_key)?[0] = args[1];
        Ok(())
    });
    jvm.bind_native_effect(THREAD, "start()V", move |vm, caller, args| {
        let thread = args[0];
        if vm.instance_field_slots(thread, &started_key)?[0] != 0 {
            return Err(vm.new_java_exception("java/lang/IllegalThreadStateException"));
        }
        let target = vm.instance_field_slots(thread, &target_key)?[0];
        vm.start_thread(caller, target)?;
        vm.instance_field_slots(thread, &started_key)?[0] = 1;
        Ok(NativeOutcome::Return(JavaReturn::Void))
    });
    jvm.bind_native_effect(THREAD, "sleep(J)V", |vm, _, args| {
        let millis = (u64::from(args[0]) | u64::from(args[1]) << 32) as i64;
        if millis < 0 {
            return Err(vm.new_java_exception("java/lang/IllegalArgumentException"));
        }
        Ok(NativeOutcome::Sleep(Duration::from_millis(millis as u64)))
    });
}

fn load_integer(jvm: &mut JVM) {
    let value_field = field(acc_field::PRIVATE | acc_field::FINAL, "value", "I");
    let signature = "(Ljava/lang/String;)Ljava/lang/Integer;";
    load_class(
        jvm,
        INTEGER,
        Some(OBJECT),
        [value_field],
        [
            native_method(acc_method::STATIC, "valueOf", signature),
            native_method(0, "intValue", "()I"),
        ],
    );
    let key = (Rc::new(INTEGER.into()), "valueI".to_owned());
    let value_key = key.clone();
    jvm.bind_native_return(INTEGER, &format!("valueOf{signature}"), move |vm, args| {
        let value = if args[0] == 0 {
            None
        } else {
            vm.get_string(args[0])?.parse::<i32>().ok()
        };
        let Some(value) = value else {
            return Err(vm.new_java_exception("java/lang/NumberFormatException"));
        };
        let reference = vm.new_instance(vm.get_class(INTEGER)?)?;
        vm.instance_field_slots(reference, &value_key)?[0] = value as u32;
        Ok(JavaReturn::One(reference))
    });
    jvm.bind_native_return(INTEGER, "intValue()I", move |vm, args| {
        Ok(JavaReturn::One(vm.instance_field_slots(args[0], &key)?[0]))
    });
}

fn load_exceptions(jvm: &mut JVM) {
    for (class, superclass) in [
        ("Throwable", OBJECT),
        ("Exception", "java/lang/Throwable"),
        ("RuntimeException", "java/lang/Exception"),
        ("ArithmeticException", "java/lang/RuntimeException"),
        ("IllegalArgumentException", "java/lang/RuntimeException"),
        (
            "IllegalThreadStateException",
            "java/lang/IllegalArgumentException",
        ),
        (
            "NumberFormatException",
            "java/lang/IllegalArgumentException",
        ),
        ("NullPointerException", "java/lang/RuntimeException"),
        ("NegativeArraySizeException", "java/lang/RuntimeException"),
        ("IndexOutOfBoundsException", "java/lang/RuntimeException"),
        (
            "StringIndexOutOfBoundsException",
            "java/lang/IndexOutOfBoundsException",
        ),
        (
            "ArrayIndexOutOfBoundsException",
            "java/lang/IndexOutOfBoundsException",
        ),
        ("Error", "java/lang/Throwable"),
        ("LinkageError", "java/lang/Error"),
        ("ExceptionInInitializerError", "java/lang/LinkageError"),
        ("NoClassDefFoundError", "java/lang/LinkageError"),
    ] {
        load_empty_constructor(jvm, &format!("java/lang/{class}"), Some(superclass));
    }
}

fn native_method(flags: u16, name: &str, descriptor: &str) -> Rc<MethodInfo> {
    method_declaration(
        acc_method::PUBLIC | acc_method::NATIVE | flags,
        name,
        descriptor,
    )
}

fn method_declaration(access_flags: u16, name: &str, descriptor: &str) -> Rc<MethodInfo> {
    let (param_types, ret_type) =
        desc::parse_method_desc(descriptor).expect("invalid native descriptor");
    Rc::new(MethodInfo {
        access_flags,
        name: Rc::new(name.into()),
        name_desc: format!("{name}{descriptor}"),
        method_body: MethodBody::None,
        ret_type,
        param_types,
    })
}

fn field(access_flags: u16, name: &str, descriptor: &str) -> Rc<FieldInfo> {
    Rc::new(FieldInfo {
        access_flags,
        name_desc: format!("{name}{descriptor}"),
        constant_value: None,
        jtype: desc::parse_field_desc(descriptor).expect("invalid native field descriptor"),
    })
}
