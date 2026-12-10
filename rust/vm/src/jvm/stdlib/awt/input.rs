use super::*;

const KEY_EVENT: &str = "java/awt/event/KeyEvent";
const MOUSE_EVENT: &str = "java/awt/event/MouseEvent";

pub(super) fn load(jvm: &mut JVM) {
    load_event(
        jvm,
        KEY_EVENT,
        [
            ("keyCode", "I", "getKeyCode"),
            ("keyChar", "C", "getKeyChar"),
        ],
    );
    load_event(jvm, MOUSE_EVENT, [("x", "I", "getX"), ("y", "I", "getY")]);
    for (adapter, event, pressed, released) in [
        (
            "java/awt/event/KeyAdapter",
            KEY_EVENT,
            "keyPressed",
            "keyReleased",
        ),
        (
            "java/awt/event/MouseAdapter",
            MOUSE_EVENT,
            "mousePressed",
            "mouseReleased",
        ),
    ] {
        let descriptor = format!("(L{event};)V");
        load_class(
            jvm,
            adapter,
            Some(OBJECT),
            [],
            [
                native_method(0, "<init>", "()V"),
                native_method(acc_method::PUBLIC, pressed, &descriptor),
                native_method(acc_method::PUBLIC, released, &descriptor),
            ],
        );
        jvm.bind_native(adapter, "<init>()V", |_, _| Ok(()));
        for method in [pressed, released] {
            jvm.bind_native(adapter, &format!("{method}{descriptor}"), |_, _| Ok(()));
        }
    }
}

fn load_event(jvm: &mut JVM, class: &str, properties: [(&str, &str, &str); 2]) {
    load_class(
        jvm,
        class,
        Some(OBJECT),
        properties.map(|(name, ty, _)| field(acc_field::PRIVATE, name, ty)),
        properties
            .map(|(_, ty, getter)| native_method(acc_method::PUBLIC, getter, &format!("(){ty}"))),
    );
    let class_name = Rc::new(class.to_owned());
    for (name, ty, getter) in properties {
        let key = (Rc::clone(&class_name), format!("{name}{ty}"));
        jvm.bind_native_return(class, &format!("{getter}(){ty}"), move |vm, args| {
            Ok(JavaReturn::One(vm.instance_field_slots(args[0], &key)?[0]))
        });
    }
}

impl JVM {
    /// Queue a key callback for a listener registered through the AWT host.
    pub fn queue_awt_key_event(
        &mut self,
        listener: u32,
        pressed: bool,
        key_code: i32,
        key_char: u16,
    ) -> Result<ThreadId> {
        let method = if pressed { "keyPressed" } else { "keyReleased" };
        self.queue_awt_input(
            listener,
            KEY_EVENT,
            method,
            [("keyCodeI", key_code as u32), ("keyCharC", key_char.into())],
        )
    }

    /// Queue a mouse callback with coordinates in the component's own pixels.
    pub fn queue_awt_mouse_event(
        &mut self,
        listener: u32,
        pressed: bool,
        x: i32,
        y: i32,
    ) -> Result<ThreadId> {
        let method = if pressed {
            "mousePressed"
        } else {
            "mouseReleased"
        };
        self.queue_awt_input(
            listener,
            MOUSE_EVENT,
            method,
            [("xI", x as u32), ("yI", y as u32)],
        )
    }

    fn queue_awt_input(
        &mut self,
        listener: u32,
        class: &str,
        method: &str,
        fields: [(&str, u32); 2],
    ) -> Result<ThreadId> {
        let event = new_object(self, class)?;
        let class_name = Rc::new(class.to_owned());
        for (name, value) in fields {
            self.instance_field_slots(event.id(), &(Rc::clone(&class_name), name.to_owned()))?[0] =
                value;
        }
        self.invoke_instance(
            listener,
            &format!("{method}(L{class};)V"),
            &[event.id()],
            true,
        )
    }
}
