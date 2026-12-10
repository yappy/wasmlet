use super::*;

fn core_vm() -> JVM {
    let mut vm = JVM::new();
    stdlib::load_core(&mut vm);
    vm
}

fn method_ref(class: &str, name: &str, descriptor: &str) -> ConstInfo {
    ConstInfo::Methodref {
        class: Rc::new(class.into()),
        name: Rc::new(name.into()),
        descriptor: Rc::new(descriptor.into()),
    }
}

fn int_field_ref(class: &str, name: &str) -> ConstInfo {
    ConstInfo::Fieldref {
        class: Rc::new(class.into()),
        name: Rc::new(name.into()),
        descriptor: Rc::new("I".into()),
    }
}

fn class_ref(name: &str) -> ConstInfo {
    ConstInfo::Class {
        name: Rc::new(name.into()),
    }
}

fn java_method(
    flags: u16,
    name: &str,
    descriptor: &str,
    max_locals: u16,
    max_stack: u16,
    code: &[u8],
    exceptions: &[ExceptionTableEntry],
) -> Rc<MethodInfo> {
    let (param_types, ret_type) = desc::parse_method_desc(descriptor).unwrap();
    Rc::new(MethodInfo {
        access_flags: flags,
        name: Rc::new(name.into()),
        descriptor: Rc::new(descriptor.into()),
        name_desc: format!("{name}{descriptor}"),
        method_body: MethodBody::Java(Code {
            max_stack,
            max_locals,
            code: code.to_vec(),
            exception_table: exceptions.to_vec(),
        }),
        ret_type,
        param_types,
    })
}

fn static_int(name: &str) -> Rc<FieldInfo> {
    Rc::new(FieldInfo {
        access_flags: acc_field::STATIC,
        name: Rc::new(name.into()),
        descriptor: Rc::new("I".into()),
        name_desc: format!("{name}I"),
        constant_value: None,
        jtype: JType::scalar_of(JComponentType::Int),
    })
}

fn load_class(
    vm: &mut JVM,
    name: &str,
    parent: &str,
    constants: Vec<ConstInfo>,
    fields: impl IntoIterator<Item = Rc<FieldInfo>>,
    methods: impl IntoIterator<Item = Rc<MethodInfo>>,
) {
    let mut class = parse::define_native_class(
        name,
        Some(parent),
        fields
            .into_iter()
            .map(|field| (field.name_desc.clone(), field))
            .collect(),
        methods
            .into_iter()
            .map(|method| (method.name_desc.clone(), method))
            .collect(),
    );
    class.constant_pool = ConstantPool { pool: constants };
    vm.load_native_class(class);
}

fn run_static(
    vm: &mut JVM,
    class: &str,
    signature: &str,
    args: &[u32],
) -> anyhow::Result<JavaReturn> {
    let class = vm.get_class(class)?;
    let method = class.get_method(signature)?;
    let id = vm.invoke_static(class, method, args, false)?;
    super::tests::run_entry(vm, id)
}

#[test]
fn applet_show_document_dispatches_to_the_host() {
    #[derive(Clone, Default)]
    struct LinkHost(Rc<std::cell::RefCell<Vec<Option<String>>>>);

    impl AwtHost for LinkHost {
        fn component_size(&mut self, _: AwtObject) -> anyhow::Result<AwtSize> {
            unreachable!()
        }

        fn document_base(&mut self, _: AwtObject) -> anyhow::Result<Option<String>> {
            Ok(Some("https://example.test/".into()))
        }

        fn event(&mut self, event: AwtEvent<'_>) -> anyhow::Result<()> {
            let AwtEvent::ShowDocument { url } = event else {
                panic!("expected showDocument");
            };
            self.0.borrow_mut().push(url.map(str::to_owned));
            Ok(())
        }

        fn draw_image(
            &mut self,
            _: AwtObject,
            _: Option<AwtObject>,
            _: i32,
            _: i32,
        ) -> anyhow::Result<bool> {
            unreachable!()
        }

        fn grab_pixels(&mut self, _: AwtObject, _: AwtRect) -> anyhow::Result<Option<Vec<u32>>> {
            unreachable!()
        }
    }

    let mut vm = core_vm();
    let host = LinkHost::default();
    load_awt(&mut vm, host.clone()).unwrap();
    load_class(
        &mut vm,
        "AppletLink",
        "java/lang/Object",
        vec![
            ConstInfo::None,
            method_ref(
                "java/applet/Applet",
                "getAppletContext",
                "()Ljava/applet/AppletContext;",
            ),
            class_ref("java/net/URL"),
            method_ref("java/net/URL", "<init>", "(Ljava/lang/String;)V"),
            ConstInfo::InterfaceMethodref {
                class: Rc::new("java/applet/AppletContext".into()),
                name: Rc::new("showDocument".into()),
                descriptor: Rc::new("(Ljava/net/URL;)V".into()),
            },
            method_ref("java/applet/Applet", "getDocumentBase", "()Ljava/net/URL;"),
        ],
        [],
        [java_method(
            acc_method::STATIC,
            "show",
            "(Ljava/applet/Applet;Ljava/lang/String;)I",
            2,
            4,
            &[
                0x2a, // aload_0
                0xb6, 0, 1, // invokevirtual getAppletContext
                0xbb, 0, 2,    // new URL
                0x59, // dup
                0x2b, // aload_1
                0xb7, 0, 3, // invokespecial URL.<init>
                0xb9, 0, 4, 2, 0,    // invokeinterface showDocument
                0x2a, // aload_0
                0xb6, 0, 1,    // invokevirtual getAppletContext
                0x2a, // aload_0
                0xb6, 0, 5, // invokevirtual getDocumentBase
                0xb9, 0, 4, 2, 0, // invokeinterface showDocument
                0x04, 0xac, // iconst_1; ireturn
            ],
            &[],
        )],
    );
    let applet = vm
        .new_instance(vm.get_class("java/applet/Applet").unwrap())
        .unwrap();
    let url = "https://example.test/legacy?q=1";
    let spec = vm.new_string(url.to_owned()).unwrap();
    for value in [spec, 0] {
        assert_eq!(
            run_static(
                &mut vm,
                "AppletLink",
                "show(Ljava/applet/Applet;Ljava/lang/String;)I",
                &[applet, value]
            )
            .unwrap(),
            JavaReturn::One(1)
        );
    }
    assert_eq!(
        *host.0.borrow(),
        [
            Some(url.to_owned()),
            Some("https://example.test/".into()),
            None,
            Some("https://example.test/".into()),
        ]
    );
}

#[test]
fn byte_and_boolean_array_instructions_narrow_values_and_check_bounds() {
    let mut vm = core_vm();
    load_class(
        &mut vm,
        "ArrayStore",
        "java/lang/Object",
        vec![],
        [],
        ["B", "Z"].into_iter().flat_map(|component| {
            [
                java_method(
                    acc_method::STATIC,
                    "store",
                    &format!("([{component}II)V"),
                    3,
                    3,
                    &[0x2a, 0x1b, 0x1c, 0x54, 0xb1], // aload_0; iload_1; iload_2; bastore; return
                    &[],
                ),
                java_method(
                    acc_method::STATIC,
                    "load",
                    &format!("([{component}I)I"),
                    2,
                    2,
                    &[0x2a, 0x1b, 0x33, 0xac], // aload_0; iload_1; baload; ireturn
                    &[],
                ),
            ]
        }),
    );

    for (component, store, load, expected) in [
        (
            JComponentType::Byte,
            "store([BII)V",
            "load([BI)I",
            [127, (-128_i32) as u32],
        ),
        (
            JComponentType::Boolean,
            "store([ZII)V",
            "load([ZI)I",
            [1, 0],
        ),
    ] {
        let array = vm
            .new_primitive_array(JType::scalar_of(component), 2)
            .unwrap();
        for (index, (value, loaded)) in [0x17f, 0x180].into_iter().zip(expected).enumerate() {
            assert_eq!(
                run_static(&mut vm, "ArrayStore", store, &[array, index as u32, value]).unwrap(),
                JavaReturn::Void
            );
            assert_eq!(
                run_static(&mut vm, "ArrayStore", load, &[array, index as u32]).unwrap(),
                JavaReturn::One(loaded)
            );
        }

        for (reference, index, exception) in [
            (0, u32::MAX, "java/lang/NullPointerException"),
            (array, u32::MAX, "java/lang/ArrayIndexOutOfBoundsException"),
            (array, 2, "java/lang/ArrayIndexOutOfBoundsException"),
        ] {
            for (signature, args) in [
                (store, &[reference, index, 0][..]),
                (load, &[reference, index][..]),
            ] {
                let error = run_static(&mut vm, "ArrayStore", signature, args).unwrap_err();
                assert_eq!(
                    error.downcast_ref::<JavaException>().unwrap().class,
                    exception
                );
            }
        }
    }
}

#[test]
fn numeric_instructions_follow_java_conversion_and_arithmetic_rules() {
    let mut vm = core_vm();
    let methods: &[(&str, &str, &[u8])] = &[
        ("negate", "(I)I", &[0x1a, 0x74, 0xac]), // iload_0; ineg; ireturn
        ("short", "(I)I", &[0x1a, 0x93, 0xac]),  // iload_0; i2s; ireturn
        ("asInt", "(D)I", &[0x26, 0x8e, 0xac]),  // dload_0; d2i; ireturn
        ("asDouble", "(I)D", &[0x1a, 0x87, 0xaf]), // iload_0; i2d; dreturn
        // Convert two ints to floats, multiply, then divide and widen to a double.
        (
            "floatCalc",
            "(III)D",
            &[0x1a, 0x86, 0x1b, 0x86, 0x6a, 0x1c, 0x86, 0x6e, 0x8d, 0xaf],
        ),
        // Divide the first value by the second one and use dup2 to square the quotient.
        ("doubleCalc", "(DD)D", &[0x26, 0x28, 0x6f, 0x5c, 0x6b, 0xaf]),
        // Duplicate two one-slot values and compute left - (right + left * right).
        (
            "duplicateInts",
            "(II)I",
            &[0x1a, 0x1b, 0x5c, 0x68, 0x60, 0x64, 0xac],
        ),
    ];
    load_class(
        &mut vm,
        "Numbers",
        "java/lang/Object",
        vec![],
        [],
        methods.iter().map(|(name, descriptor, code)| {
            java_method(acc_method::STATIC, name, descriptor, 4, 4, code, &[])
        }),
    );
    let mut run =
        |signature, args: &[u32]| run_static(&mut vm, "Numbers", signature, args).unwrap();
    assert_eq!(
        run("negate(I)I", &[i32::MIN as u32]),
        JavaReturn::One(i32::MIN as u32)
    );
    assert_eq!(run("negate(I)I", &[17]), JavaReturn::One((-17_i32) as u32));
    assert_eq!(
        run("short(I)I", &[0x1234_8001]),
        JavaReturn::One((-32767_i32) as u32)
    );
    assert_eq!(
        run("duplicateInts(II)I", &[7, 3]),
        JavaReturn::One((-17_i32) as u32)
    );

    for (value, expected) in [
        (-12.75_f64, -12),
        (12.75, 12),
        (f64::NAN, 0),
        (f64::INFINITY, i32::MAX),
        (-3.0e9, i32::MIN),
    ] {
        assert_eq!(
            run("asInt(D)I", &wide_slots(value.to_bits())),
            JavaReturn::One(expected as u32)
        );
    }
    let double = |value: f64| JavaReturn::Two(wide_slots(value.to_bits()));
    assert_eq!(
        run("asDouble(I)D", &[i32::MIN as u32]),
        double(f64::from(i32::MIN))
    );
    assert_eq!(
        run("floatCalc(III)D", &[16_777_217, 1, 1]),
        double(16_777_216.0)
    );
    assert_eq!(run("floatCalc(III)D", &[3, 5, 2]), double(7.5));
    assert_eq!(
        run("floatCalc(III)D", &[0, 1, (-1_i32) as u32]),
        double(-0.0)
    );
    assert_eq!(run("floatCalc(III)D", &[3, 5, 0]), double(f64::INFINITY));

    for (left, right, expected) in [(7.5_f64, 2.5_f64, 9.0), (7.5, -0.0, f64::INFINITY)] {
        let [left_low, left_high] = wide_slots(left.to_bits());
        let [right_low, right_high] = wide_slots(right.to_bits());
        assert_eq!(
            run(
                "doubleCalc(DD)D",
                &[left_low, left_high, right_low, right_high]
            ),
            double(expected)
        );
    }
}

#[test]
fn double_locals_preserve_both_slots_and_validate_the_second_slot() {
    let mut vm = core_vm();
    load_class(
        &mut vm,
        "DoubleLocals",
        "java/lang/Object",
        vec![],
        [],
        [
            java_method(
                acc_method::STATIC,
                "copy",
                "(D)D",
                257,
                2,
                &[
                    0x26, 0x49, // dload_0; dstore_2
                    0x28, 0x48, // dload_2; dstore_1
                    0x27, 0x4a, // dload_1; dstore_3
                    0x29, 0x47, // dload_3; dstore_0
                    0x26, 0x39, 255, // dload_0; dstore 255
                    0x18, 255, 0xaf, // dload 255; dreturn
                ],
                &[],
            ),
            java_method(
                acc_method::STATIC,
                "badLoad",
                "(D)D",
                2,
                2,
                &[0x27, 0xaf],
                &[],
            ),
            java_method(
                acc_method::STATIC,
                "badStore",
                "(D)D",
                2,
                2,
                &[0x26, 0x48, 0x26, 0xaf],
                &[],
            ),
        ],
    );
    let slots = wide_slots(0x400f_1234_5678_9abc);
    assert_eq!(
        run_static(&mut vm, "DoubleLocals", "copy(D)D", &slots).unwrap(),
        JavaReturn::Two(slots)
    );
    for signature in ["badLoad(D)D", "badStore(D)D"] {
        let error = run_static(&mut vm, "DoubleLocals", signature, &slots).unwrap_err();
        assert!(
            format!("{error:#}").contains("invalid local variable index"),
            "{error:#}"
        );
    }
}

#[test]
fn initializes_superclasses_and_dispatches_virtual_methods() {
    let mut vm = core_vm();
    let static_method = acc_method::STATIC;
    load_class(
        &mut vm,
        "Parent",
        "java/lang/Object",
        vec![ConstInfo::None, int_field_ref("Parent", "base")],
        [static_int("base")],
        [
            java_method(
                static_method,
                "<clinit>",
                "()V",
                0,
                1,
                &[0x10, 10, 0xb3, 0, 1, 0xb1],
                &[],
            ), // base = 10
            java_method(acc_method::PUBLIC, "read", "()I", 1, 1, &[0x05, 0xac], &[]),
        ],
    );
    load_class(
        &mut vm,
        "Child",
        "Parent",
        vec![
            ConstInfo::None,
            int_field_ref("Child", "base"),
            int_field_ref("Child", "value"),
        ],
        [static_int("value")],
        [
            java_method(
                static_method,
                "<clinit>",
                "()V",
                0,
                2,
                &[0xb2, 0, 1, 0x04, 0x60, 0xb3, 0, 2, 0xb1],
                &[],
            ), // value = base + 1
            java_method(
                static_method,
                "readStatic",
                "()I",
                0,
                1,
                &[0xb2, 0, 2, 0xac],
                &[],
            ),
            java_method(acc_method::PUBLIC, "read", "()I", 1, 1, &[0x06, 0xac], &[]),
        ],
    );
    load_class(
        &mut vm,
        "Driver",
        "java/lang/Object",
        vec![
            ConstInfo::None,
            method_ref("Parent", "read", "()I"),
            method_ref("Child", "readStatic", "()I"),
        ],
        [],
        [java_method(
            static_method,
            "sum",
            "(LParent;)I",
            1,
            2,
            &[0x2a, 0xb6, 0, 1, 0xb8, 0, 2, 0x60, 0xac],
            &[],
        )],
    );
    let child = vm.new_instance(vm.get_class("Child").unwrap()).unwrap();
    assert_eq!(
        run_static(&mut vm, "Driver", "sum(LParent;)I", &[child]).unwrap(),
        JavaReturn::One(14)
    );

    vm.class_rt
        .get_mut("Child")
        .unwrap()
        .static_fields
        .get_mut("valueI")
        .unwrap()[0] = 20;
    assert_eq!(
        run_static(&mut vm, "Child", "readStatic()I", &[]).unwrap(),
        JavaReturn::One(20)
    );
}

#[test]
fn unwinds_java_calls_and_remembers_failed_class_initialization() {
    let mut vm = core_vm();
    let static_method = acc_method::STATIC;
    load_class(
        &mut vm,
        "Broken",
        "java/lang/Object",
        vec![ConstInfo::None, method_ref("Broken", "fail", "()V")],
        [],
        [
            java_method(
                static_method,
                "<clinit>",
                "()V",
                0,
                0,
                &[0xb8, 0, 1, 0xb1],
                &[],
            ),
            java_method(static_method, "fail", "()V", 0, 1, &[0x01, 0xbf], &[]), // throw null
            java_method(static_method, "read", "()I", 0, 1, &[0x03, 0xac], &[]),
        ],
    );
    load_class(
        &mut vm,
        "Driver",
        "java/lang/Object",
        vec![
            ConstInfo::None,
            method_ref("Broken", "read", "()I"),
            class_ref("java/lang/ExceptionInInitializerError"),
            class_ref("java/lang/LinkageError"),
        ],
        [],
        [java_method(
            static_method,
            "read",
            "()I",
            0,
            1,
            &[0xb8, 0, 1, 0xac, 0x57, 0x04, 0xac, 0x57, 0x05, 0xac],
            &[
                ExceptionTableEntry {
                    start_pc: 0,
                    end_pc: 3,
                    handler_pc: 4,
                    catch_type: 2,
                },
                ExceptionTableEntry {
                    start_pc: 0,
                    end_pc: 3,
                    handler_pc: 7,
                    catch_type: 3,
                },
            ],
        )],
    );
    assert_eq!(
        run_static(&mut vm, "Driver", "read()I", &[]).unwrap(),
        JavaReturn::One(1)
    );
    assert_eq!(
        run_static(&mut vm, "Driver", "read()I", &[]).unwrap(),
        JavaReturn::One(2)
    );
}

#[test]
fn returns_two_slot_values_through_java_calls() {
    let mut vm = core_vm();
    let static_method = acc_method::STATIC;
    load_class(
        &mut vm,
        "Driver",
        "java/lang/Object",
        vec![
            ConstInfo::None,
            ConstInfo::Long {
                bytes: 0x1234_5678_9abc_def0,
            },
            method_ref("Driver", "value", "()J"),
        ],
        [],
        [
            java_method(
                static_method,
                "value",
                "()J",
                0,
                2,
                &[0x14, 0, 1, 0xad],
                &[],
            ),
            java_method(
                static_method,
                "relay",
                "()J",
                0,
                2,
                &[0xb8, 0, 2, 0xad],
                &[],
            ),
        ],
    );
    assert_eq!(
        run_static(&mut vm, "Driver", "relay()J", &[]).unwrap(),
        JavaReturn::Two([0x9abc_def0, 0x1234_5678])
    );
}

#[test]
fn a_second_thread_waits_for_class_initialization_to_finish() {
    for fails in [false, true] {
        let mut vm = core_vm();
        let mut initializer = vec![0x14, 0, 1, 0xb8, 0, 2]; // Thread.sleep(7)
        if fails {
            initializer.extend([0x01, 0xbf]); // throw null
        } else {
            initializer.extend([0x08, 0xb3, 0, 3, 0xb1]); // value = 5
        }
        load_class(
            &mut vm,
            "Slow",
            "java/lang/Object",
            vec![
                ConstInfo::None,
                ConstInfo::Long { bytes: 7 },
                method_ref("java/lang/Thread", "sleep", "(J)V"),
                int_field_ref("Slow", "value"),
            ],
            [static_int("value")],
            [
                java_method(
                    acc_method::STATIC,
                    "<clinit>",
                    "()V",
                    0,
                    2,
                    &initializer,
                    &[],
                ),
                java_method(
                    acc_method::STATIC,
                    "read",
                    "()I",
                    0,
                    1,
                    &[0xb2, 0, 3, 0xac],
                    &[],
                ),
            ],
        );
        let class = vm.get_class("Slow").unwrap();
        let class_name = Rc::clone(&class.this_class);
        let read = class.get_method("read()I").unwrap();
        let owner = vm
            .invoke_static(Rc::clone(&class), Rc::clone(&read), &[], false)
            .unwrap();
        let waiter = vm.invoke_static(class, read, &[], false).unwrap();

        assert!(matches!(vm.tick(|| Duration::ZERO, 100), RunStatus::Ready));
        let deadline = Duration::from_millis(7);
        assert!(matches!(
            vm.tick(|| Duration::ZERO, 100),
            RunStatus::WaitingUntil(until) if until == deadline
        ));
        assert_eq!(vm.class_waiters[&class_name][0].id, waiter);

        for (expected, error_class) in [
            (owner, "java/lang/ExceptionInInitializerError"),
            (waiter, "java/lang/NoClassDefFoundError"),
        ] {
            let RunStatus::Finished(id, result) = vm.tick(|| deadline, 100) else {
                panic!("expected the thread to finish after class initialization");
            };
            assert_eq!(id, expected);
            if fails {
                let error = result.unwrap_err();
                assert_eq!(
                    error.downcast_ref::<JavaException>().unwrap().class,
                    error_class
                );
            } else {
                assert_eq!(result.unwrap(), JavaReturn::One(5));
            }
        }
        assert!(matches!(vm.tick(|| deadline, 100), RunStatus::Idle));
    }
}

#[test]
fn instruction_budget_yields_even_during_a_bytecode_loop() {
    let mut vm = core_vm();
    load_class(
        &mut vm,
        "Driver",
        "java/lang/Object",
        vec![],
        [],
        [
            java_method(acc_method::STATIC, "loop", "()V", 0, 0, &[0xa7, 0, 0], &[]),
            java_method(acc_method::STATIC, "read", "()I", 0, 1, &[0x04, 0xac], &[]),
        ],
    );
    let class = vm.get_class("Driver").unwrap();
    let looping = class.get_method("loop()V").unwrap();
    let reading = class.get_method("read()I").unwrap();
    vm.invoke_static(Rc::clone(&class), looping, &[], false)
        .unwrap();
    let reader = vm.invoke_static(class, reading, &[], false).unwrap();

    assert!(matches!(vm.tick(|| Duration::ZERO, 10), RunStatus::Ready));
    assert!(matches!(
        vm.tick(|| Duration::ZERO, 10),
        RunStatus::Finished(id, Ok(JavaReturn::One(1))) if id == reader
    ));
}

#[test]
fn sleep_uses_signed_long_milliseconds_and_the_clock_at_suspension() {
    let mut vm = core_vm();
    let class = vm.get_class("java/lang/Thread").unwrap();
    let sleep = class.get_method("sleep(J)V").unwrap();
    let sleeper = vm
        .invoke_static(Rc::clone(&class), Rc::clone(&sleep), &[5, 1], false)
        .unwrap();
    let mut clock = [Duration::ZERO, Duration::from_millis(10)].into_iter();
    let deadline = Duration::from_millis((1 << 32) + 15);
    assert!(matches!(
        vm.tick(|| clock.next().unwrap(), 10),
        RunStatus::WaitingUntil(until) if until == deadline
    ));

    let invalid = vm
        .invoke_static(class, sleep, &[0, u32::MAX], false)
        .unwrap();
    let RunStatus::Finished(id, Err(error)) = vm.tick(|| Duration::from_millis(10), 10) else {
        panic!("expected negative sleep to throw");
    };
    assert_eq!(id, invalid);
    assert_eq!(
        error.downcast_ref::<JavaException>().unwrap().class,
        "java/lang/IllegalArgumentException"
    );
    assert!(matches!(
        vm.tick(|| deadline, 10),
        RunStatus::Finished(id, Ok(JavaReturn::Void)) if id == sleeper
    ));
}
