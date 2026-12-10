mod desc;
mod gc;
mod jvm_impl;
mod op;
mod parse;
mod stdlib;

use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    time::Duration,
};

pub use op::next_op;
pub use stdlib::load_core as stdlib_load_core;
pub use stdlib::{
    AwtEvent, AwtHost, AwtImageSource, AwtListener, AwtObject, AwtRect, AwtSize, load_awt,
};

pub struct JVM {
    classes: HashMap<String, Rc<JClass>>,
    class_rt: HashMap<String, JClassRuntimeInfo>,
    /// Weak cache of interned strings. Zero is reserved for null.
    strings: HashMap<Rc<String>, u32>,
    heap: Vec<Option<HeapObject>>,
    free_objects: Vec<u32>,
    allocated_since_gc: usize,
    host_roots: HashMap<u32, usize>,
    in_tick: bool,
    awt: Option<stdlib::AwtBinding>,
    native_methods: HashMap<(String, String), NativeBinding>,
    applet_parameters: HashMap<String, Rc<String>>,
    next_thread_id: u64,
    ready_threads: VecDeque<JThreadContext>,
    sleeping_threads: Vec<(Duration, JThreadContext)>,
    class_waiters: HashMap<Rc<String>, Vec<JThreadContext>>,
}

enum HeapObject {
    String(Rc<String>),
    ReferenceArray(Vec<u32>),
    PrimitiveArray(JType, Vec<u32>),
    Instance(Instance),
}

struct Instance {
    class: Rc<JClass>,
    // Include the declaring class so a field hidden by a subclass has its own slots.
    fields: HashMap<InstanceFieldKey, FieldSlots>,
}

struct FieldSlots {
    values: [u32; 2],
    is_reference: bool,
}

type InstanceFieldKey = (Rc<String>, String);

type NativeBinding =
    Rc<dyn Fn(&mut JVM, &mut JThreadContext, &[u32]) -> anyhow::Result<NativeOutcome>>;

enum NativeOutcome {
    Return(JavaReturn),
    Sleep(Duration),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadId(u64);

#[derive(Debug)]
pub enum RunStatus {
    Ready,
    WaitingUntil(Duration),
    Blocked,
    Idle,
    Finished(ThreadId, anyhow::Result<JavaReturn>),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum JavaReturn {
    #[default]
    Void,
    One(u32),
    Two([u32; 2]),
}

impl JavaReturn {
    fn slots(&self) -> &[u32] {
        match self {
            Self::Void => &[],
            Self::One(slot) => std::slice::from_ref(slot),
            Self::Two(slots) => slots,
        }
    }
}

#[derive(Debug)]
struct JThreadContext {
    id: ThreadId,
    stack: Vec<Slot>,
    frames: Vec<JStackFrame>,
    entry: Option<EntryCall>,
    entry_result: JavaReturn,
    entry_result_is_reference: bool,
    initializers: Vec<ClassInitializer>,
    // When requested for lifecycle callbacks, hold spawned threads until this
    // entry returns or first blocks.
    deferred_threads: Option<Vec<JThreadContext>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Primitive(u32),
    Reference(u32),
}

impl Slot {
    fn bits(self) -> u32 {
        match self {
            Self::Primitive(bits) | Self::Reference(bits) => bits,
        }
    }

    fn typed(bits: u32, is_reference: bool) -> Self {
        if is_reference {
            Self::Reference(bits)
        } else {
            Self::Primitive(bits)
        }
    }
}

#[derive(Debug)]
struct EntryCall {
    class: Rc<JClass>,
    method: Rc<MethodInfo>,
    args: Vec<u32>,
    initialize: bool,
}

#[derive(Debug)]
struct ClassInitializer {
    class: Rc<JClass>,
    depth: usize,
    phase: InitializationPhase,
}

#[derive(Clone, Copy, Debug)]
enum InitializationPhase {
    Superclass,
    Body,
    Complete,
}

#[derive(Debug)]
struct JStackFrame {
    /// Range in [JThreadContext] stack. (size = max_locals + max_stack)
    range: std::ops::Range<u32>,
    /// Operand stack top. (initial = max_locals)
    sp: u32,
    /// Program counter.
    pc: u32,
    /// Opcode address, retained while a callee runs.
    instruction_pc: u32,
    class: Rc<JClass>,
    method: Rc<MethodInfo>,
}

#[derive(Debug, Clone)]
pub enum JValue {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(Rc<String>),
}

#[derive(Debug, PartialEq, Eq)]
struct JType {
    array_dim: usize,
    ctype: JComponentType,
}

impl JType {
    fn is_reference(&self) -> bool {
        self.array_dim != 0 || matches!(self.ctype, JComponentType::Object(_))
    }

    fn slot_count(&self) -> usize {
        if self.array_dim == 0
            && matches!(self.ctype, JComponentType::Long | JComponentType::Double)
        {
            2
        } else {
            1
        }
    }

    fn scalar_of(ctype: JComponentType) -> Self {
        Self {
            array_dim: 0,
            ctype,
        }
    }
    fn array_of(ctype: JComponentType, array_dim: usize) -> Self {
        Self { array_dim, ctype }
    }

    fn narrow_slot(&self, value: u32) -> u32 {
        if self.array_dim != 0 {
            return value;
        }
        match self.ctype {
            JComponentType::Boolean => value & 1,
            JComponentType::Byte => i32::from(value as i8) as u32,
            JComponentType::Char => u32::from(value as u16),
            JComponentType::Short => i32::from(value as i16) as u32,
            _ => value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum JComponentType {
    Boolean,
    Byte,
    Char,
    Short,
    Int,
    Long,
    Float,
    Double,
    Object(String),
}

#[allow(dead_code)]
pub mod acc_class {
    /// Declared public; may be accessed from outside its package.
    pub const PUBLIC: u16 = 0x0001;
    /// Declared final; no subclasses allowed.
    pub const FINAL: u16 = 0x0010;
    /// Treat superclass methods specially when invoked by the invokespecial instruction.
    pub const SUPER: u16 = 0x0020;
    /// Is an interface, not a class.
    pub const INTERFACE: u16 = 0x0200;
    /// Declared abstract; must not be instantiated.
    pub const ABSTRACT: u16 = 0x0400;
    /// Declared synthetic; not present in the source code.
    pub const SYNTHETIC: u16 = 0x1000;
    /// Declared as an annotation type.
    pub const ANNOTATION: u16 = 0x2000;
    /// Declared as a class that is not intended to be instantiated.
    pub const ENUM: u16 = 0x4000;
}

#[allow(dead_code)]
pub mod acc_field {
    /// Declared public; may be accessed from outside its package.
    pub const PUBLIC: u16 = 0x0001;
    /// Declared private; usable only within the defining class.
    pub const PRIVATE: u16 = 0x0002;
    /// Declared protected; may be accessed within subclasses.
    pub const PROTECTED: u16 = 0x0004;
    /// Declared static.
    pub const STATIC: u16 = 0x0008;
    /// Declared final; never directly assigned to after object construction (JLS §17.5).
    pub const FINAL: u16 = 0x0010;
    /// Declared volatile; cannot be cached.
    pub const VOLATILE: u16 = 0x0040;
    /// Declared transient; not written or read by a persistent object manager.
    pub const TRANSIENT: u16 = 0x0080;
    /// Declared synthetic; not present in the source code.
    pub const SYNTHETIC: u16 = 0x1000;
    /// Declared as an element of an enum.
    pub const ENUM: u16 = 0x4000;
}

#[allow(dead_code)]
pub mod acc_method {
    /// Declared public; may be accessed from outside its package.
    pub const PUBLIC: u16 = 0x0001;
    /// Declared private; accessible only within the defining class.
    pub const PRIVATE: u16 = 0x0002;
    /// Declared protected; may be accessed within subclasses.
    pub const PROTECTED: u16 = 0x0004;
    /// Declared static.
    pub const STATIC: u16 = 0x0008;
    /// Declared final; may not be overridden.
    pub const FINAL: u16 = 0x0010;
    /// Declared synchronized; invocation is wrapped by a monitor use.
    pub const SYNCHRONIZED: u16 = 0x0020;
    /// A bridge method, generated by the compiler.
    pub const BRIDGE: u16 = 0x0040;
    /// Declared with variable number of arguments.
    pub const VARARGS: u16 = 0x0080;
    /// Declared native; implemented in a language other than Java.
    pub const NATIVE: u16 = 0x0100;
    /// Declared abstract; no implementation is provided.
    pub const ABSTRACT: u16 = 0x0400;
    /// Declared strictfp; floating-point mode is FP-strict
    pub const STRICT: u16 = 0x0800;
    /// Declared synthetic; not present in the source code.
    pub const SYNTHETIC: u16 = 0x1000;
}

#[allow(dead_code)]
#[derive(Debug)]
pub struct JClass {
    constant_pool: ConstantPool,
    access_flags: u16,
    this_class: Rc<String>,
    super_class: Option<Rc<String>>,
    interfaces: Vec<Rc<String>>,
    fields: HashMap<String, Rc<FieldInfo>>,
    methods: HashMap<String, Rc<MethodInfo>>,
    // attributes
}

#[derive(Default)]
struct JClassRuntimeInfo {
    initialization: Initialization,
    static_fields: HashMap<String, FieldSlots>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Initialization {
    #[default]
    Pending,
    Running(ThreadId),
    Done,
    Failed,
}

#[derive(Debug)]
struct ConstantPool {
    pool: Vec<ConstInfo>,
}

#[derive(Debug, Clone)]
enum ConstInfo {
    None,
    Class {
        name: Rc<String>,
    },
    Fieldref {
        class: Rc<String>,
        name: Rc<String>,
        descriptor: Rc<String>,
    },
    Methodref {
        class: Rc<String>,
        name: Rc<String>,
        descriptor: Rc<String>,
    },
    InterfaceMethodref {
        class: Rc<String>,
        name: Rc<String>,
        descriptor: Rc<String>,
    },
    String {
        string: Rc<String>,
    },
    Integer {
        bytes: i32,
    },
    Float {
        bytes: f32,
    },
    Long {
        bytes: i64,
    },
    Double {
        bytes: f64,
    },
    NameAndType {
        name: Rc<String>,
        descriptor: Rc<String>,
    },
    Utf8 {
        bytes: Rc<String>,
    },
}

#[derive(Debug)]
pub struct FieldInfo {
    access_flags: u16,
    name: Rc<String>,
    descriptor: Rc<String>,
    name_desc: String,
    // attributes
    constant_value: Option<JValue>,

    // parsed
    jtype: JType,
}

type NativeFunc = Box<dyn FnMut(/* TODO */)>;

enum MethodCode {
    /// No code attribute
    None,
    /// JVM instructions
    JOp(Code),
    /// Native function call
    Native(NativeFunc),
}

impl std::fmt::Debug for MethodCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        match self {
            Self::None => f.write_str("None"),
            Self::JOp(code) => f.debug_tuple("JOp").field(code).finish(),
            Self::Native(_) => f.write_str("Native"),
        }
    }
}

#[derive(Debug)]
pub struct MethodInfo {
    access_flags: u16,
    name: Rc<String>,
    descriptor: Rc<String>,
    name_desc: String,
    // attributes
    pub method_body: MethodBody,

    // parsed
    ret_type: Option<JType>,
    param_types: Vec<JType>,
}

#[derive(Debug)]
enum Attribute {
    ConstantValue(JValue),
    Code(Code),
}

type NativeMathod = Box<dyn FnMut()>;

pub enum MethodBody {
    None,
    Java(Code),
    Native(NativeMathod),
}

impl std::fmt::Debug for MethodBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut ds = f.debug_struct("MethodBody");
        match self {
            Self::None => ds.field("None", &""),
            Self::Java(jc) => ds.field("Java", jc),
            Self::Native(_) => ds.field("Native", &"(native fn)"),
        }
        .finish()
    }
}

pub struct Code {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    pub exception_table: Vec<ExceptionTableEntry>,
    // attributes
}

impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Code")
            .field("max_stack", &self.max_stack)
            .field("max_locals", &self.max_locals)
            .field("code_len", &self.code.len())
            .field("exception_table", &self.exception_table)
            .finish()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ExceptionTableEntry {
    pub start_pc: u16,
    pub end_pc: u16,
    pub handler_pc: u16,
    pub catch_type: u16,
}
