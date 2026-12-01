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
    let mut thread = JThreadContext::default();
    vm.invoke_static(&mut thread, class, method, args)?;
    let result = vm.run(&mut thread);
    assert!(thread.frames.is_empty());
    assert!(thread.stack.is_empty());
    result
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
