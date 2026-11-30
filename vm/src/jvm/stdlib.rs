use super::*;
use std::collections::HashMap;
use std::rc::Rc;

pub fn load_core(jvm: &mut JVM) {
    load_empty_constructor(jvm, "java/lang/Object", None);
    load_empty_constructor(jvm, "java/applet/Applet", Some("java/lang/Object"));
    jvm.load_native_class(java_lang_system());
}

fn load_empty_constructor(jvm: &mut JVM, class: &str, superclass: Option<&str>) {
    let constructor = MethodInfo {
        access_flags: acc_method::PUBLIC | acc_method::NATIVE,
        name: Rc::new("<init>".into()),
        descriptor: Rc::new("()V".into()),
        name_desc: "<init>()V".into(),
        method_body: MethodBody::None,
        ret_type: None,
        param_types: vec![],
    };
    let methods = HashMap::from([(constructor.name_desc.clone(), Rc::new(constructor))]);
    jvm.load_native_class(parse::define_native_class(
        class,
        superclass,
        HashMap::new(),
        methods,
    ));
    jvm.bind_native(class, "<init>()V", |_, _| Ok(()));
}

fn define_field(access_flags: u16, name: &str, descriptor: &str) -> FieldInfo {
    let name = name.to_string();
    let descriptor = descriptor.to_string();
    let name_desc = format!("{name}{descriptor}");
    let jtype = desc::parse_field_desc(&descriptor).expect("invalid field desc");

    FieldInfo {
        access_flags,
        name: Rc::new(name),
        descriptor: Rc::new(descriptor),
        name_desc,
        constant_value: Some(JValue::Null),
        jtype,
    }
}

fn java_lang_system() -> JClass {
    let mut fields = HashMap::new();
    let methods = HashMap::new();

    let name = "out";
    let field = define_field(
        acc_field::PUBLIC | acc_field::STATIC,
        name,
        "Ljava/io/PrintStream;",
    );
    fields.insert(name.to_string(), Rc::new(field));

    parse::define_native_class(
        "java/lang/System",
        Some("java/lang/Object"),
        fields,
        methods,
    )
}
