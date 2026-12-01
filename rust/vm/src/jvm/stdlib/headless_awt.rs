use super::*;

const DIMENSION: &str = "java/awt/Dimension";
const IMAGE: &str = "java/awt/Image";
const GRAPHICS: &str = "java/awt/Graphics";
const COLOR: &str = "java/awt/Color";
const URL: &str = "java/net/URL";
const PIXEL_GRABBER: &str = "java/awt/image/PixelGrabber";

type Logger = Rc<dyn Fn(&str)>;

/// Bind the AWT calls used by applet startup to a host logger and dummy objects.
/// Call after loading the core classes and before executing the applet.
pub fn load_headless_awt(jvm: &mut JVM, width: i32, height: i32, log: impl Fn(&str) + 'static) {
    let log: Logger = Rc::new(log);
    load_class(jvm, URL, Some(OBJECT), [], []);
    load_class(
        jvm,
        IMAGE,
        Some(OBJECT),
        [],
        [native_method(0, "getGraphics", "()Ljava/awt/Graphics;")],
    );
    bind_logged_object(
        jvm,
        &log,
        IMAGE,
        "getGraphics()Ljava/awt/Graphics;",
        GRAPHICS,
    );
    bind_logged_object(jvm, &log, APPLET, "getDocumentBase()Ljava/net/URL;", URL);
    let image_log = Rc::clone(&log);
    jvm.bind_native_return(
        APPLET,
        "getImage(Ljava/net/URL;Ljava/lang/String;)Ljava/awt/Image;",
        move |vm, args| {
            let filename = if args[2] == 0 {
                "<null>"
            } else {
                vm.get_string(args[2])?
            };
            image_log(&format!("java/applet/Applet.getImage({filename})"));
            Ok(JavaReturn::One(vm.new_instance(vm.get_class(IMAGE)?)?))
        },
    );
    bind_logged_object(
        jvm,
        &log,
        COMPONENT,
        "createImage(II)Ljava/awt/Image;",
        IMAGE,
    );
    bind_logged_object(
        jvm,
        &log,
        COMPONENT,
        "createImage(Ljava/awt/image/ImageProducer;)Ljava/awt/Image;",
        IMAGE,
    );
    for signature in [
        "addKeyListener(Ljava/awt/event/KeyListener;)V",
        "addMouseListener(Ljava/awt/event/MouseListener;)V",
        "repaint()V",
    ] {
        bind_logged_void(jvm, &log, COMPONENT, signature);
    }

    load_class(
        jvm,
        DIMENSION,
        Some(OBJECT),
        [
            field(acc_field::PUBLIC, "width", "I"),
            field(acc_field::PUBLIC, "height", "I"),
        ],
        [],
    );
    let size_log = Rc::clone(&log);
    let dimension = Rc::new(DIMENSION.to_owned());
    let width_key = (Rc::clone(&dimension), "widthI".to_owned());
    let height_key = (dimension, "heightI".to_owned());
    jvm.bind_native_return(COMPONENT, "getSize()Ljava/awt/Dimension;", move |vm, _| {
        size_log(&format!("java/awt/Component.getSize() -> {width}x{height}"));
        let reference = vm.new_instance(vm.get_class(DIMENSION)?)?;
        vm.instance_field_slots(reference, &width_key)?[0] = width as u32;
        vm.instance_field_slots(reference, &height_key)?[0] = height as u32;
        Ok(JavaReturn::One(reference))
    });

    load_color(jvm, &log);
    let draw_image = "(Ljava/awt/Image;IILjava/awt/image/ImageObserver;)Z";
    load_class(
        jvm,
        GRAPHICS,
        Some(OBJECT),
        [],
        [
            native_method(0, "drawImage", draw_image),
            native_method(0, "setColor", "(Ljava/awt/Color;)V"),
            native_method(0, "fillRect", "(IIII)V"),
        ],
    );
    let draw_log = Rc::clone(&log);
    jvm.bind_native_return(
        GRAPHICS,
        &format!("drawImage{draw_image}"),
        move |_, args| {
            draw_log(&format!(
                "java/awt/Graphics.drawImage(x={}, y={})",
                args[2] as i32, args[3] as i32
            ));
            Ok(JavaReturn::One(u32::from(args[1] != 0)))
        },
    );
    bind_logged_void(jvm, &log, GRAPHICS, "setColor(Ljava/awt/Color;)V");
    bind_logged_void(jvm, &log, GRAPHICS, "fillRect(IIII)V");

    load_logged_class(
        jvm,
        &log,
        "java/awt/MediaTracker",
        &[
            ("<init>", "(Ljava/awt/Component;)V"),
            ("addImage", "(Ljava/awt/Image;I)V"),
            ("waitForID", "(I)V"),
        ],
    );
    load_logged_class(
        jvm,
        &log,
        "java/awt/image/MemoryImageSource",
        &[("<init>", "(II[III)V")],
    );
    for class in ["java/awt/event/KeyAdapter", "java/awt/event/MouseAdapter"] {
        load_logged_class(jvm, &log, class, &[("<init>", "()V")]);
    }

    let pixel_grabber_constructor = "(Ljava/awt/Image;IIII[III)V";
    load_class(
        jvm,
        PIXEL_GRABBER,
        Some(OBJECT),
        [],
        [
            native_method(0, "<init>", pixel_grabber_constructor),
            native_method(0, "grabPixels", "()Z"),
        ],
    );
    bind_logged_void(
        jvm,
        &log,
        PIXEL_GRABBER,
        &format!("<init>{pixel_grabber_constructor}"),
    );
    jvm.bind_native_return(PIXEL_GRABBER, "grabPixels()Z", move |_, _| {
        log("java/awt/image/PixelGrabber.grabPixels() -> blank image");
        Ok(JavaReturn::One(1))
    });
}

fn load_color(jvm: &mut JVM, log: &Logger) {
    let colors = [
        "black", "white", "red", "green", "blue", "cyan", "magenta", "yellow",
    ];
    let descriptor = "Ljava/awt/Color;";
    load_class(
        jvm,
        COLOR,
        Some(OBJECT),
        colors.map(|name| {
            field(
                acc_field::PUBLIC | acc_field::STATIC | acc_field::FINAL,
                name,
                descriptor,
            )
        }),
        [
            native_method(acc_method::STATIC, "<clinit>", "()V"),
            native_method(0, "<init>", "(III)V"),
        ],
    );
    jvm.bind_native(COLOR, "<clinit>()V", move |vm, _| {
        let class = vm.get_class(COLOR)?;
        for name in colors {
            let reference = vm.new_instance(Rc::clone(&class))?;
            let fields = &mut vm.class_rt.get_mut(COLOR).unwrap().static_fields;
            *fields.get_mut(&format!("{name}{descriptor}")).unwrap() = [reference, 0];
        }
        Ok(())
    });
    bind_logged_void(jvm, log, COLOR, "<init>(III)V");
}

fn load_logged_class(jvm: &mut JVM, log: &Logger, class: &str, methods: &[(&str, &str)]) {
    load_class(
        jvm,
        class,
        Some(OBJECT),
        [],
        methods
            .iter()
            .map(|&(name, descriptor)| native_method(0, name, descriptor)),
    );
    for &(name, descriptor) in methods {
        bind_logged_void(jvm, log, class, &format!("{name}{descriptor}"));
    }
}

fn bind_logged_void(jvm: &mut JVM, log: &Logger, class: &str, signature: &str) {
    let log = Rc::clone(log);
    let message = format!("{class}.{signature}");
    jvm.bind_native(class, signature, move |_, _| {
        log(&message);
        Ok(())
    });
}

fn bind_logged_object(
    jvm: &mut JVM,
    log: &Logger,
    class: &str,
    signature: &str,
    result: &'static str,
) {
    let log = Rc::clone(log);
    let message = format!("{class}.{signature}");
    jvm.bind_native_return(class, signature, move |vm, _| {
        log(&message);
        Ok(JavaReturn::One(vm.new_instance(vm.get_class(result)?)?))
    });
}
