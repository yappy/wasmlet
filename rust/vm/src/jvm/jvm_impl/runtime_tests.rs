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
fn bastore_narrows_byte_and_boolean_values_and_checks_bounds() {
    let mut vm = core_vm();
    let bytecode = [
        0x2a, // aload_0
        0x1b, // iload_1
        0x1c, // iload_2
        0x54, // bastore
        0xb1, // return
    ];
    load_class(
        &mut vm,
        "ArrayStore",
        "java/lang/Object",
        vec![],
        [],
        ["([BII)V", "([ZII)V"].map(|descriptor| {
            java_method(
                acc_method::STATIC,
                "store",
                descriptor,
                3,
                3,
                &bytecode,
                &[],
            )
        }),
    );

    for (component, signature, expected) in [
        (
            JComponentType::Byte,
            "store([BII)V",
            [127, (-128_i32) as u32],
        ),
        (JComponentType::Boolean, "store([ZII)V", [1, 0]),
    ] {
        let array = vm
            .new_primitive_array(JType::scalar_of(component), 2)
            .unwrap();
        for (index, value) in [0x17f, 0x180].into_iter().enumerate() {
            assert_eq!(
                run_static(
                    &mut vm,
                    "ArrayStore",
                    signature,
                    &[array, index as u32, value]
                )
                .unwrap(),
                JavaReturn::Void
            );
        }
        let HeapObject::PrimitiveArray(_, slots) = vm.object(array).unwrap() else {
            panic!("expected a primitive array");
        };
        assert_eq!(slots.as_slice(), expected);

        for (reference, index, exception) in [
            (0, u32::MAX, "java/lang/NullPointerException"),
            (array, u32::MAX, "java/lang/ArrayIndexOutOfBoundsException"),
            (array, 2, "java/lang/ArrayIndexOutOfBoundsException"),
        ] {
            let error =
                run_static(&mut vm, "ArrayStore", signature, &[reference, index, 0]).unwrap_err();
            assert_eq!(
                error.downcast_ref::<JavaException>().unwrap().class,
                exception
            );
        }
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
