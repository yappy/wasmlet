use std::{borrow::Cow, cell::RefCell, collections::HashSet, ops::Range};

use anyhow::{Context, Result, ensure};

use super::*;

mod input;

const DIMENSION: &str = "java/awt/Dimension";
const IMAGE: &str = "java/awt/Image";
const GRAPHICS: &str = "java/awt/Graphics";
const COLOR: &str = "java/awt/Color";
const FONT: &str = "java/awt/Font";
const URL: &str = "java/net/URL";
const APPLET_CONTEXT: &str = "java/applet/AppletContext";
const HOST_APPLET_CONTEXT: &str = "wasmlet/AwtAppletContext";
const MEDIA_TRACKER: &str = "java/awt/MediaTracker";
const IMAGE_SOURCE: &str = "java/awt/image/MemoryImageSource";
const PIXEL_GRABBER: &str = "java/awt/image/PixelGrabber";

/// Identity of a live Java object within this VM, usable as a key for host resources.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AwtObject(u32);

impl AwtObject {
    pub fn id(self) -> u32 {
        self.0
    }

    fn optional(slot: u32) -> Option<Self> {
        (slot != 0).then_some(Self(slot))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AwtSize {
    pub width: i32,
    pub height: i32,
}

impl AwtSize {
    pub fn pixel_count(self) -> Result<usize> {
        let width = usize::try_from(self.width).context("negative image width")?;
        let height = usize::try_from(self.height).context("negative image height")?;
        width.checked_mul(height).context("image size overflow")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AwtRect {
    pub x: i32,
    pub y: i32,
    pub size: AwtSize,
}

pub enum AwtImageSource<'a> {
    File {
        base: Option<&'a str>,
        filename: Option<&'a str>,
    },
    Blank(AwtSize),
    /// Pixels are packed in row order as 0xAARRGGBB.
    Argb {
        size: AwtSize,
        pixels: &'a [u32],
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AwtListener {
    Key,
    Mouse,
}

pub enum AwtEvent<'a> {
    ShowDocument {
        url: Option<&'a str>,
    },
    CreateImage {
        image: AwtObject,
        source: AwtImageSource<'a>,
    },
    GetGraphics {
        graphics: AwtObject,
        image: AwtObject,
    },
    SetColor {
        graphics: AwtObject,
        rgb: [u8; 3],
    },
    FillRect {
        graphics: AwtObject,
        rect: AwtRect,
    },
    FillOval {
        graphics: AwtObject,
        rect: AwtRect,
    },
    Polygon {
        graphics: AwtObject,
        points: Vec<i32>,
        fill: bool,
    },
    CopyArea {
        graphics: AwtObject,
        source: AwtRect,
        dx: i32,
        dy: i32,
    },
    DrawString {
        graphics: AwtObject,
        text: &'a str,
        x: i32,
        y: i32,
        font_name: &'a str,
        style: i32,
        size: i32,
    },
    AddListener {
        component: AwtObject,
        kind: AwtListener,
        listener: AwtObject,
    },
    TrackImage {
        tracker: AwtObject,
        image: Option<AwtObject>,
        id: i32,
    },
    WaitForImages {
        tracker: AwtObject,
        id: i32,
    },
    Repaint {
        component: AwtObject,
    },
}

/// Synchronous platform calls made during a VM tick. Queue work such as repaint
/// for the caller to process after the tick returns.
pub trait AwtHost {
    fn component_size(&mut self, component: AwtObject) -> Result<AwtSize>;
    fn document_base(&mut self, applet: AwtObject) -> Result<Option<String>>;
    fn event(&mut self, event: AwtEvent<'_>) -> Result<()>;
    /// Drop host resources for collected objects. The VM may reuse these IDs.
    fn release_objects(&mut self, _objects: &[u32]) {}
    fn draw_image(
        &mut self,
        graphics: AwtObject,
        image: Option<AwtObject>,
        x: i32,
        y: i32,
    ) -> Result<bool>;
    /// Return a tightly packed ARGB rectangle, or None if pixels are unavailable.
    fn grab_pixels(&mut self, image: AwtObject, rect: AwtRect) -> Result<Option<Vec<u32>>>;
}

pub(in crate::jvm) struct AwtState {
    host: Box<dyn AwtHost>,
    urls: HashMap<u32, String>,
    image_sources: HashMap<u32, PixelBuffer>,
    pixel_grabbers: HashMap<u32, (AwtObject, AwtRect, PixelBuffer)>,
    references: HashMap<u32, Vec<u32>>,
    host_objects: HashSet<u32>,
}

pub(in crate::jvm) type Binding = Rc<RefCell<AwtState>>;

impl AwtState {
    pub(in crate::jvm) fn trace(&self, owner: u32, pending: &mut Vec<u32>) {
        if let Some(buffer) = self.image_sources.get(&owner) {
            pending.push(buffer.array);
        }
        if let Some((image, _, buffer)) = self.pixel_grabbers.get(&owner) {
            pending.extend([image.id(), buffer.array]);
        }
        if let Some(references) = self.references.get(&owner) {
            pending.extend(references);
        }
    }

    pub(in crate::jvm) fn sweep(&mut self, is_live: impl Fn(u32) -> bool) {
        self.urls.retain(|owner, _| is_live(*owner));
        self.image_sources.retain(|owner, _| is_live(*owner));
        self.pixel_grabbers.retain(|owner, _| is_live(*owner));
        self.references.retain(|owner, _| is_live(*owner));
        let mut released = Vec::new();
        self.host_objects.retain(|owner| {
            if is_live(*owner) {
                true
            } else {
                released.push(*owner);
                false
            }
        });
        if !released.is_empty() {
            self.host.release_objects(&released);
        }
    }
}

/// Install a host for the lifetime of a VM, after loading the core classes.
pub fn load_awt(jvm: &mut JVM, host: impl AwtHost + 'static) -> Result<()> {
    jvm.get_class(APPLET)
        .context("load the core classes before AWT")?;
    ensure!(
        !jvm.classes.contains_key(DIMENSION),
        "AWT is already installed"
    );
    let state = Rc::new(RefCell::new(AwtState {
        host: Box::new(host),
        urls: HashMap::new(),
        image_sources: HashMap::new(),
        pixel_grabbers: HashMap::new(),
        references: HashMap::new(),
        host_objects: HashSet::new(),
    }));

    load_applet_urls(jvm, &state);
    load_applet_images(jvm, &state);
    load_component_methods(jvm, &state);
    load_color(jvm);
    load_font(jvm);
    load_graphics(jvm, &state);
    load_media_tracker(jvm, &state);
    load_pixel_classes(jvm, &state);
    input::load(jvm);
    jvm.awt = Some(state);
    Ok(())
}

fn load_applet_urls(jvm: &mut JVM, state: &Binding) {
    load_class(
        jvm,
        URL,
        Some(OBJECT),
        [],
        [native_method(0, "<init>", "(Ljava/lang/String;)V")],
    );
    bind_void(
        jvm,
        state,
        URL,
        "<init>(Ljava/lang/String;)V",
        |state, vm, args| {
            if let Some(spec) = AwtObject::optional(args[1]) {
                state
                    .urls
                    .insert(args[0], vm.get_string(spec.0)?.to_owned());
            }
            Ok(())
        },
    );
    bind(
        jvm,
        state,
        APPLET,
        "getDocumentBase()Ljava/net/URL;",
        |state, vm, args| {
            let Some(base) = state.host.document_base(AwtObject(args[0]))? else {
                return Ok(JavaReturn::One(0));
            };
            let url = new_object(vm, URL)?;
            state.urls.insert(url.0, base);
            Ok(JavaReturn::One(url.0))
        },
    );

    let descriptor = "(Ljava/net/URL;)V";
    let declaration = method_declaration(
        acc_method::PUBLIC | acc_method::ABSTRACT,
        "showDocument",
        descriptor,
    );
    let mut interface = parse::define_native_class(
        APPLET_CONTEXT,
        Some(OBJECT),
        HashMap::new(),
        HashMap::from([(declaration.name_desc.clone(), declaration)]),
    );
    interface.access_flags = acc_class::PUBLIC | acc_class::INTERFACE | acc_class::ABSTRACT;
    let implementation = native_method(0, "showDocument", descriptor);
    let mut context = parse::define_native_class(
        HOST_APPLET_CONTEXT,
        Some(OBJECT),
        HashMap::new(),
        HashMap::from([(implementation.name_desc.clone(), implementation)]),
    );
    context.interfaces.push(Rc::clone(&interface.this_class));
    jvm.load_native_class(interface);
    jvm.load_native_class(context);
    jvm.bind_native_return(
        APPLET,
        "getAppletContext()Ljava/applet/AppletContext;",
        |vm, _| Ok(JavaReturn::One(new_object(vm, HOST_APPLET_CONTEXT)?.0)),
    );
    bind_void(
        jvm,
        state,
        HOST_APPLET_CONTEXT,
        "showDocument(Ljava/net/URL;)V",
        |state, _, args| {
            let url = state.urls.get(&args[1]).map(String::as_str);
            state.host.event(AwtEvent::ShowDocument { url })
        },
    );
}

fn load_applet_images(jvm: &mut JVM, state: &Binding) {
    load_class(
        jvm,
        IMAGE,
        Some(OBJECT),
        [],
        [native_method(0, "getGraphics", "()Ljava/awt/Graphics;")],
    );
    bind(
        jvm,
        state,
        IMAGE,
        "getGraphics()Ljava/awt/Graphics;",
        |state, vm, args| {
            let graphics = new_object(vm, GRAPHICS)?;
            state.host_objects.insert(graphics.id());
            state.references.insert(graphics.id(), vec![args[0]]);
            state.host.event(AwtEvent::GetGraphics {
                graphics,
                image: AwtObject(args[0]),
            })?;
            Ok(JavaReturn::One(graphics.0))
        },
    );
    bind(
        jvm,
        state,
        APPLET,
        "getImage(Ljava/net/URL;Ljava/lang/String;)Ljava/awt/Image;",
        |state, vm, args| {
            let image = new_object(vm, IMAGE)?;
            state.host_objects.insert(image.id());
            let filename = AwtObject::optional(args[2])
                .map(|name| vm.get_string(name.0))
                .transpose()?;
            let source = AwtImageSource::File {
                base: state.urls.get(&args[1]).map(String::as_str),
                filename,
            };
            state.host.event(AwtEvent::CreateImage { image, source })?;
            Ok(JavaReturn::One(image.0))
        },
    );
}

fn load_component_methods(jvm: &mut JVM, state: &Binding) {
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
    let width = (Rc::new(DIMENSION.to_owned()), "widthI".to_owned());
    let height = (Rc::clone(&width.0), "heightI".to_owned());
    bind(
        jvm,
        state,
        COMPONENT,
        "getSize()Ljava/awt/Dimension;",
        move |state, vm, args| {
            let size = state.host.component_size(AwtObject(args[0]))?;
            let dimension = new_object(vm, DIMENSION)?;
            vm.instance_field_slots(dimension.0, &width)?[0] = size.width as u32;
            vm.instance_field_slots(dimension.0, &height)?[0] = size.height as u32;
            Ok(JavaReturn::One(dimension.0))
        },
    );
    bind(
        jvm,
        state,
        COMPONENT,
        "createImage(II)Ljava/awt/Image;",
        |state, vm, args| {
            let image = new_object(vm, IMAGE)?;
            state.host_objects.insert(image.id());
            let source = AwtImageSource::Blank(size(&args[1..]));
            state.host.event(AwtEvent::CreateImage { image, source })?;
            Ok(JavaReturn::One(image.0))
        },
    );
    bind(
        jvm,
        state,
        COMPONENT,
        "createImage(Ljava/awt/image/ImageProducer;)Ljava/awt/Image;",
        |state, vm, args| {
            let buffer = state
                .image_sources
                .get(&args[1])
                .context("unsupported image producer")?;
            let image = new_object(vm, IMAGE)?;
            state.host_objects.insert(image.id());
            let pixels = buffer.packed(vm.int_array_mut(buffer.array)?)?;
            let source = AwtImageSource::Argb {
                size: buffer.size,
                pixels: &pixels,
            };
            state.host.event(AwtEvent::CreateImage { image, source })?;
            Ok(JavaReturn::One(image.0))
        },
    );
    for (method, kind) in [
        (
            "addKeyListener(Ljava/awt/event/KeyListener;)V",
            AwtListener::Key,
        ),
        (
            "addMouseListener(Ljava/awt/event/MouseListener;)V",
            AwtListener::Mouse,
        ),
    ] {
        bind_void(jvm, state, COMPONENT, method, move |state, _, args| {
            if let Some(listener) = AwtObject::optional(args[1]) {
                state.host_objects.insert(args[0]);
                state
                    .references
                    .entry(args[0])
                    .or_default()
                    .push(listener.id());
                state.host.event(AwtEvent::AddListener {
                    component: AwtObject(args[0]),
                    kind,
                    listener,
                })?;
            }
            Ok(())
        });
    }
    bind_void(jvm, state, COMPONENT, "repaint()V", |state, _, args| {
        state.host.event(AwtEvent::Repaint {
            component: AwtObject(args[0]),
        })
    });
}

fn load_graphics(jvm: &mut JVM, state: &Binding) {
    let draw_image = "(Ljava/awt/Image;IILjava/awt/image/ImageObserver;)Z";
    let font_key = (
        Rc::new(GRAPHICS.to_owned()),
        "fontLjava/awt/Font;".to_owned(),
    );
    load_class(
        jvm,
        GRAPHICS,
        Some(OBJECT),
        [field(acc_field::PRIVATE, "font", "Ljava/awt/Font;")],
        [
            native_method(0, "drawImage", draw_image),
            native_method(0, "setColor", "(Ljava/awt/Color;)V"),
            native_method(0, "fillRect", "(IIII)V"),
            native_method(0, "fillOval", "(IIII)V"),
            native_method(0, "drawPolygon", "([I[II)V"),
            native_method(0, "fillPolygon", "([I[II)V"),
            native_method(0, "copyArea", "(IIIIII)V"),
            native_method(0, "setFont", "(Ljava/awt/Font;)V"),
            native_method(0, "drawString", "(Ljava/lang/String;II)V"),
        ],
    );
    bind(
        jvm,
        state,
        GRAPHICS,
        &format!("drawImage{draw_image}"),
        |state, _, args| {
            let drawn = state.host.draw_image(
                AwtObject(args[0]),
                AwtObject::optional(args[1]),
                args[2] as i32,
                args[3] as i32,
            )?;
            Ok(JavaReturn::One(u32::from(drawn)))
        },
    );
    let rgb = (Rc::new(COLOR.to_owned()), "rgbI".to_owned());
    bind_void(
        jvm,
        state,
        GRAPHICS,
        "setColor(Ljava/awt/Color;)V",
        move |state, vm, args| {
            if let Some(color) = AwtObject::optional(args[1]) {
                let [_, r, g, b] = vm.instance_field_slots(color.0, &rgb)?[0].to_be_bytes();
                state.host.event(AwtEvent::SetColor {
                    graphics: AwtObject(args[0]),
                    rgb: [r, g, b],
                })?;
            }
            Ok(())
        },
    );
    bind_void(jvm, state, GRAPHICS, "fillRect(IIII)V", |state, _, args| {
        state.host.event(AwtEvent::FillRect {
            graphics: AwtObject(args[0]),
            rect: rect(&args[1..]),
        })
    });
    bind_void(jvm, state, GRAPHICS, "fillOval(IIII)V", |state, _, args| {
        state.host.event(AwtEvent::FillOval {
            graphics: AwtObject(args[0]),
            rect: rect(&args[1..]),
        })
    });
    for (method, fill) in [
        ("drawPolygon([I[II)V", false),
        ("fillPolygon([I[II)V", true),
    ] {
        bind_void(jvm, state, GRAPHICS, method, move |state, vm, args| {
            if args[1] == 0 || args[2] == 0 {
                return Err(vm.new_java_exception("java/lang/NullPointerException"));
            }
            let count = args[3] as i32;
            if count < 0 {
                return Err(vm.new_java_exception("java/lang/NegativeArraySizeException"));
            }
            let count = count as usize;
            let xs = vm.int_array_values(args[1])?;
            let ys = vm.int_array_values(args[2])?;
            if xs.len() < count || ys.len() < count {
                return Err(vm.new_java_exception("java/lang/ArrayIndexOutOfBoundsException"));
            }
            let mut points = Vec::with_capacity(count * 2);
            for index in 0..count {
                points.extend([xs[index], ys[index]]);
            }
            state.host.event(AwtEvent::Polygon {
                graphics: AwtObject(args[0]),
                points,
                fill,
            })
        });
    }
    bind_void(
        jvm,
        state,
        GRAPHICS,
        "copyArea(IIIIII)V",
        |state, _, args| {
            state.host.event(AwtEvent::CopyArea {
                graphics: AwtObject(args[0]),
                source: rect(&args[1..5]),
                dx: args[5] as i32,
                dy: args[6] as i32,
            })
        },
    );
    let graphics_font = font_key.clone();
    jvm.bind_native(GRAPHICS, "setFont(Ljava/awt/Font;)V", move |vm, args| {
        if args[1] != 0 {
            vm.instance_field_slots(args[0], &graphics_font)?[0] = args[1];
        }
        Ok(())
    });
    let [name_key, style_key, size_key] = font_fields();
    bind_void(
        jvm,
        state,
        GRAPHICS,
        "drawString(Ljava/lang/String;II)V",
        move |state, vm, args| {
            if args[1] == 0 {
                return Err(vm.new_java_exception("java/lang/NullPointerException"));
            }
            let font = vm.instance_field_slots(args[0], &font_key)?[0];
            let (name, style, size) = if font == 0 {
                (0, 0, 12)
            } else {
                (
                    vm.instance_field_slots(font, &name_key)?[0],
                    vm.instance_field_slots(font, &style_key)?[0] as i32,
                    vm.instance_field_slots(font, &size_key)?[0] as i32,
                )
            };
            state.host.event(AwtEvent::DrawString {
                graphics: AwtObject(args[0]),
                text: vm.get_string(args[1])?,
                x: args[2] as i32,
                y: args[3] as i32,
                font_name: if name == 0 {
                    "Dialog"
                } else {
                    vm.get_string(name)?
                },
                style,
                size,
            })
        },
    );
}

fn font_fields() -> [InstanceFieldKey; 3] {
    let class = Rc::new(FONT.to_owned());
    ["nameLjava/lang/String;", "styleI", "sizeI"].map(|name| (Rc::clone(&class), name.to_owned()))
}

fn load_font(jvm: &mut JVM) {
    load_class(
        jvm,
        FONT,
        Some(OBJECT),
        [
            field(acc_field::PRIVATE, "name", "Ljava/lang/String;"),
            field(acc_field::PRIVATE, "style", "I"),
            field(acc_field::PRIVATE, "size", "I"),
        ],
        [native_method(0, "<init>", "(Ljava/lang/String;II)V")],
    );
    let fields = font_fields();
    jvm.bind_native(FONT, "<init>(Ljava/lang/String;II)V", move |vm, args| {
        let style = if args[2] <= 3 { args[2] } else { 0 };
        for (key, value) in fields.iter().zip([args[1], style, args[3]]) {
            vm.instance_field_slots(args[0], key)?[0] = value;
        }
        Ok(())
    });
}

impl JVM {
    /// Allocate a Graphics object for a surface managed by the host.
    /// Release its host root when the surface is no longer needed.
    pub fn new_awt_graphics(&mut self) -> Result<AwtObject> {
        let graphics = new_object(self, GRAPHICS)?;
        self.retain_reference(graphics.id())?;
        if let Some(state) = &self.awt {
            state.borrow_mut().host_objects.insert(graphics.id());
        }
        Ok(graphics)
    }
}

fn load_color(jvm: &mut JVM) {
    let colors = [
        ("black", 0x000000),
        ("white", 0xffffff),
        ("red", 0xff0000),
        ("green", 0x00ff00),
        ("blue", 0x0000ff),
        ("cyan", 0x00ffff),
        ("magenta", 0xff00ff),
        ("yellow", 0xffff00),
    ];
    let descriptor = "Ljava/awt/Color;";
    let rgb_field = field(acc_field::PRIVATE, "rgb", "I");
    let rgb_key = (Rc::new(COLOR.to_owned()), rgb_field.name_desc.clone());
    load_class(
        jvm,
        COLOR,
        Some(OBJECT),
        [rgb_field].into_iter().chain(colors.map(|(name, _)| {
            field(
                acc_field::PUBLIC | acc_field::STATIC | acc_field::FINAL,
                name,
                descriptor,
            )
        })),
        [
            native_method(acc_method::STATIC, "<clinit>", "()V"),
            native_method(0, "<init>", "(III)V"),
        ],
    );
    let constant_color = rgb_key.clone();
    jvm.bind_native(COLOR, "<clinit>()V", move |vm, _| {
        for (name, rgb) in colors {
            let color = new_object(vm, COLOR)?;
            vm.instance_field_slots(color.0, &constant_color)?[0] = rgb;
            let fields = &mut vm.class_rt.get_mut(COLOR).unwrap().static_fields;
            fields
                .get_mut(&format!("{name}{descriptor}"))
                .unwrap()
                .values = [color.0, 0];
        }
        Ok(())
    });
    jvm.bind_native(COLOR, "<init>(III)V", move |vm, args| {
        let [_, r, g, b] = args else { unreachable!() };
        if [r, g, b].into_iter().any(|&component| component > 255) {
            return Err(vm.new_java_exception("java/lang/IllegalArgumentException"));
        }
        vm.instance_field_slots(args[0], &rgb_key)?[0] = r << 16 | g << 8 | b;
        Ok(())
    });
}

fn load_media_tracker(jvm: &mut JVM, state: &Binding) {
    let constructor = "(Ljava/awt/Component;)V";
    let add_image = "(Ljava/awt/Image;I)V";
    load_class(
        jvm,
        MEDIA_TRACKER,
        Some(OBJECT),
        [],
        [
            native_method(0, "<init>", constructor),
            native_method(0, "addImage", add_image),
            native_method(0, "waitForID", "(I)V"),
        ],
    );
    jvm.bind_native(
        MEDIA_TRACKER,
        &format!("<init>{constructor}"),
        |_, _| Ok(()),
    );
    bind_void(
        jvm,
        state,
        MEDIA_TRACKER,
        &format!("addImage{add_image}"),
        |state, _, args| {
            state.host_objects.insert(args[0]);
            state.references.entry(args[0]).or_default().push(args[1]);
            state.host.event(AwtEvent::TrackImage {
                tracker: AwtObject(args[0]),
                image: AwtObject::optional(args[1]),
                id: args[2] as i32,
            })
        },
    );
    bind_void(
        jvm,
        state,
        MEDIA_TRACKER,
        "waitForID(I)V",
        |state, _, args| {
            state.host_objects.insert(args[0]);
            state.host.event(AwtEvent::WaitForImages {
                tracker: AwtObject(args[0]),
                id: args[1] as i32,
            })
        },
    );
}

fn load_pixel_classes(jvm: &mut JVM, state: &Binding) {
    let source_signature = "(II[III)V";
    load_class(
        jvm,
        IMAGE_SOURCE,
        Some(OBJECT),
        [],
        [native_method(0, "<init>", source_signature)],
    );
    bind_void(
        jvm,
        state,
        IMAGE_SOURCE,
        &format!("<init>{source_signature}"),
        |state, _, args| {
            state
                .image_sources
                .insert(args[0], PixelBuffer::new(size(&args[1..]), &args[3..]));
            Ok(())
        },
    );
    let grabber_signature = "(Ljava/awt/Image;IIII[III)V";
    load_class(
        jvm,
        PIXEL_GRABBER,
        Some(OBJECT),
        [],
        [
            native_method(0, "<init>", grabber_signature),
            native_method(0, "grabPixels", "()Z"),
        ],
    );
    bind_void(
        jvm,
        state,
        PIXEL_GRABBER,
        &format!("<init>{grabber_signature}"),
        |state, _, args| {
            let area = rect(&args[2..]);
            let buffer = PixelBuffer::new(area.size, &args[6..]);
            state
                .pixel_grabbers
                .insert(args[0], (AwtObject(args[1]), area, buffer));
            Ok(())
        },
    );
    bind(
        jvm,
        state,
        PIXEL_GRABBER,
        "grabPixels()Z",
        |state, vm, args| {
            let &(image, area, buffer) = state
                .pixel_grabbers
                .get(&args[0])
                .context("uninitialized pixel grabber")?;
            let destination = vm.int_array_mut(buffer.array)?;
            let rows = buffer.rows(destination.len())?;
            let Some(pixels) = state.host.grab_pixels(image, area)? else {
                return Ok(JavaReturn::One(0));
            };
            ensure!(
                pixels.len() == buffer.size.pixel_count()?,
                "AWT host returned the wrong pixel count"
            );
            if !pixels.is_empty() {
                for (row, pixels) in rows.zip(pixels.chunks_exact(buffer.size.width as usize)) {
                    destination[row].copy_from_slice(pixels);
                }
            }
            Ok(JavaReturn::One(1))
        },
    );
}

#[derive(Clone, Copy)]
struct PixelBuffer {
    size: AwtSize,
    array: u32,
    offset: i32,
    stride: i32,
}

impl PixelBuffer {
    fn new(size: AwtSize, slots: &[u32]) -> Self {
        Self {
            size,
            array: slots[0],
            offset: slots[1] as i32,
            stride: slots[2] as i32,
        }
    }

    fn rows(self, length: usize) -> Result<impl Iterator<Item = Range<usize>>> {
        let count = self.size.pixel_count()?;
        let height = if count == 0 { 0 } else { self.size.height };
        let width = i64::from(self.size.width);
        let start = i64::from(self.offset);
        let stride = i64::from(self.stride);
        if height > 0 {
            // Both ends cover every row, including layouts with a negative stride.
            let last = start + i64::from(height - 1) * stride;
            ensure!(
                start.min(last) >= 0 && start.max(last) + width <= length as i64,
                "pixel rectangle is outside its array"
            );
        }
        Ok((0..height).map(move |row| {
            let offset = start + i64::from(row) * stride;
            offset as usize..(offset + width) as usize
        }))
    }

    fn packed(self, pixels: &[u32]) -> Result<Cow<'_, [u32]>> {
        let rows = self.rows(pixels.len())?;
        let count = self.size.pixel_count()?;
        if count == 0 {
            return Ok(Cow::Borrowed(&[]));
        }
        if self.stride == self.size.width || self.size.height == 1 {
            let start = self.offset as usize;
            return Ok(Cow::Borrowed(&pixels[start..start + count]));
        }
        let mut packed = Vec::new();
        packed.try_reserve_exact(count)?;
        for row in rows {
            packed.extend_from_slice(&pixels[row]);
        }
        Ok(Cow::Owned(packed))
    }
}

fn size(slots: &[u32]) -> AwtSize {
    AwtSize {
        width: slots[0] as i32,
        height: slots[1] as i32,
    }
}

fn rect(slots: &[u32]) -> AwtRect {
    AwtRect {
        x: slots[0] as i32,
        y: slots[1] as i32,
        size: size(&slots[2..]),
    }
}

fn new_object(vm: &mut JVM, class: &str) -> Result<AwtObject> {
    Ok(AwtObject(vm.new_instance(vm.get_class(class)?)?))
}

fn bind(
    jvm: &mut JVM,
    state: &Binding,
    class: &str,
    signature: &str,
    method: impl Fn(&mut AwtState, &mut JVM, &[u32]) -> Result<JavaReturn> + 'static,
) {
    let state = Rc::clone(state);
    jvm.bind_native_return(class, signature, move |vm, args| {
        let mut state = state.try_borrow_mut()?;
        method(&mut state, vm, args)
    });
}

fn bind_void(
    jvm: &mut JVM,
    state: &Binding,
    class: &str,
    signature: &str,
    method: impl Fn(&mut AwtState, &mut JVM, &[u32]) -> Result<()> + 'static,
) {
    bind(jvm, state, class, signature, move |state, vm, args| {
        method(state, vm, args)?;
        Ok(JavaReturn::Void)
    });
}
