use super::*;

const OBJECT: &str = "java/lang/Object";
const APPLET: &str = "java/applet/Applet";
const THREAD: &str = "java/lang/Thread";
const INTEGER: &str = "java/lang/Integer";

pub fn load_core(jvm: &mut JVM) {
    load_empty_constructor(jvm, OBJECT, None);
    load_empty_constructor(jvm, "java/lang/String", Some(OBJECT));
    load_exceptions(jvm);
    load_applet(jvm);
    load_thread(jvm);
    load_integer(jvm);

    let out = field(
        acc_field::PUBLIC | acc_field::STATIC,
        "out",
        "Ljava/io/PrintStream;",
    );
    load_class(jvm, "java/lang/System", Some(OBJECT), [out], []);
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

fn load_applet(jvm: &mut JVM) {
    let signature = "(Ljava/lang/String;)Ljava/lang/String;";
    load_class(
        jvm,
        APPLET,
        Some(OBJECT),
        [],
        [
            native_method(0, "<init>", "()V"),
            native_method(0, "getParameter", signature),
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
        ("IndexOutOfBoundsException", "java/lang/RuntimeException"),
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
    let (param_types, ret_type) =
        desc::parse_method_desc(descriptor).expect("invalid native descriptor");
    Rc::new(MethodInfo {
        access_flags: acc_method::PUBLIC | acc_method::NATIVE | flags,
        name: Rc::new(name.into()),
        descriptor: Rc::new(descriptor.into()),
        name_desc: format!("{name}{descriptor}"),
        method_body: MethodBody::None,
        ret_type,
        param_types,
    })
}

fn field(access_flags: u16, name: &str, descriptor: &str) -> Rc<FieldInfo> {
    Rc::new(FieldInfo {
        access_flags,
        name: Rc::new(name.into()),
        descriptor: Rc::new(descriptor.into()),
        name_desc: format!("{name}{descriptor}"),
        constant_value: None,
        jtype: desc::parse_field_desc(descriptor).expect("invalid native field descriptor"),
    })
}
