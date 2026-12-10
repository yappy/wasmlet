use super::*;
use anyhow::Context;

#[derive(Debug)]
struct JavaException {
    reference: u32,
    class: String,
}

impl std::fmt::Display for JavaException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "uncaught Java exception: {}", self.class)
    }
}

impl std::error::Error for JavaException {}

fn wide_slots(bits: u64) -> [u32; 2] {
    [bits as u32, (bits >> 32) as u32]
}

impl JVM {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_class(&mut self, bin: &[u8]) -> anyhow::Result<()> {
        let cls = super::parse::parse_class_file(bin)?;
        let clsname = cls.this_class.to_string();
        self.classes.insert(clsname.clone(), Rc::new(cls));
        self.class_rt.insert(clsname, Default::default());

        Ok(())
    }

    pub fn load_native_class(&mut self, cls: JClass) {
        let clsname = cls.this_class.to_string();
        self.classes.insert(clsname.clone(), Rc::new(cls));
        self.class_rt.insert(clsname, Default::default());
    }

    pub fn get_class(&self, name: &str) -> anyhow::Result<Rc<JClass>> {
        self.classes
            .get(name)
            .with_context(|| format!("class not found: {name}"))
            .map(Rc::clone)
    }

    fn initialization_needed(&mut self, thread: ThreadId, class: &JClass) -> anyhow::Result<bool> {
        match self.class_rt[class.this_class.as_str()].initialization {
            Initialization::Pending => Ok(true),
            Initialization::Running(owner) => Ok(owner != thread),
            Initialization::Done => Ok(false),
            Initialization::Failed => {
                Err(self.new_java_exception("java/lang/NoClassDefFoundError"))
            }
        }
    }

    fn request_initialization(
        &mut self,
        th: &mut JThreadContext,
        class: Rc<JClass>,
    ) -> anyhow::Result<Option<ThreadStep>> {
        if !self.initialization_needed(th.id, &class)? {
            return Ok(None);
        }
        if let Initialization::Running(_) = self.class_rt[class.this_class.as_str()].initialization
        {
            return Ok(Some(ThreadStep::WaitForClass(Rc::clone(&class.this_class))));
        }
        let runtime = self.class_rt.get_mut(class.this_class.as_str()).unwrap();
        runtime.initialization = Initialization::Running(th.id);
        th.initializers.push(ClassInitializer {
            class: Rc::clone(&class),
            depth: th.frames.len(),
            phase: InitializationPhase::Superclass,
        });
        self.prepare_static_fields(&class)?;
        Ok(None)
    }

    fn prepare_static_fields(&mut self, class: &JClass) -> anyhow::Result<()> {
        let mut fields = HashMap::new();
        for field in class
            .fields
            .values()
            .filter(|field| field.access_flags & acc_field::STATIC != 0)
        {
            let slots = match &field.constant_value {
                None => [0; 2],
                Some(JValue::Int(value)) => [field.jtype.narrow_slot(*value as u32), 0],
                Some(JValue::Float(value)) => [value.to_bits(), 0],
                Some(JValue::Long(value)) => wide_slots(*value as u64),
                Some(JValue::Double(value)) => wide_slots(value.to_bits()),
                Some(JValue::String(text)) => [self.intern_string(Rc::clone(text))?, 0],
            };
            fields.insert(
                field.name_desc.clone(),
                FieldSlots {
                    values: slots,
                    is_reference: field.jtype.is_reference(),
                },
            );
        }
        self.class_rt
            .get_mut(class.this_class.as_str())
            .unwrap()
            .static_fields = fields;
        Ok(())
    }

    fn advance_initializer(&mut self, th: &mut JThreadContext) -> anyhow::Result<ThreadStep> {
        let index = th.initializers.len() - 1;
        let initializer = &th.initializers[index];
        let class = Rc::clone(&initializer.class);
        match initializer.phase {
            InitializationPhase::Superclass => {
                if class.access_flags & acc_class::INTERFACE == 0
                    && let Some(superclass) = &class.super_class
                    && let Some(wait) =
                        self.request_initialization(th, self.get_class(superclass)?)?
                {
                    return Ok(wait);
                }
                th.initializers[index].phase = InitializationPhase::Body;
            }
            InitializationPhase::Body => {
                th.initializers[index].phase = InitializationPhase::Complete;
                if let Some(method) = class.methods.get("<clinit>()V").cloned()
                    && let Some(NativeOutcome::Sleep(duration)) =
                        self.invoke_method(th, class, method, &[])?
                {
                    return Ok(ThreadStep::Sleep(duration));
                }
            }
            InitializationPhase::Complete => {
                th.initializers.pop();
                self.complete_initialization(&class, Initialization::Done);
            }
        }
        Ok(ThreadStep::Continue)
    }

    fn complete_initialization(&mut self, class: &JClass, result: Initialization) {
        self.class_rt
            .get_mut(class.this_class.as_str())
            .unwrap()
            .initialization = result;
        if let Some(waiters) = self.class_waiters.remove(&class.this_class) {
            self.ready_threads.extend(waiters);
        }
    }

    fn allocate(&mut self, object: HeapObject) -> anyhow::Result<u32> {
        let allocation = object.allocation_size();
        let reference = if let Some(reference) = self.free_objects.pop() {
            self.heap[(reference - 1) as usize] = Some(object);
            reference
        } else {
            let reference = u32::try_from(self.heap.len())?
                .checked_add(1)
                .context("heap reference overflow")?;
            self.heap.push(Some(object));
            reference
        };
        self.allocated_since_gc = self.allocated_since_gc.saturating_add(allocation);
        Ok(reference)
    }

    fn object_index(reference: u32) -> anyhow::Result<usize> {
        let index = reference.checked_sub(1).context("null reference")?;
        Ok(index as usize)
    }

    pub(super) fn object(&self, reference: u32) -> anyhow::Result<&HeapObject> {
        self.heap
            .get(Self::object_index(reference)?)
            .and_then(Option::as_ref)
            .context("invalid heap reference")
    }

    pub(super) fn int_array_mut(&mut self, reference: u32) -> anyhow::Result<&mut [u32]> {
        let index = Self::object_index(reference)?;
        match self.heap.get_mut(index).and_then(Option::as_mut) {
            Some(HeapObject::PrimitiveArray(element, slots))
                if element.ctype == JComponentType::Int =>
            {
                Ok(slots)
            }
            _ => anyhow::bail!("reference is not an int array"),
        }
    }

    pub(super) fn int_array_values(&self, reference: u32) -> anyhow::Result<Vec<i32>> {
        match self.object(reference)? {
            HeapObject::PrimitiveArray(element, slots) if element.ctype == JComponentType::Int => {
                Ok(slots.iter().map(|slot| *slot as i32).collect())
            }
            _ => anyhow::bail!("reference is not an int array"),
        }
    }

    fn class_hierarchy(&self, mut class: Rc<JClass>) -> anyhow::Result<Vec<Rc<JClass>>> {
        let mut hierarchy = Vec::new();
        loop {
            anyhow::ensure!(
                hierarchy.len() < self.classes.len(),
                "cyclic superclass chain"
            );
            hierarchy.push(Rc::clone(&class));
            let Some(superclass) = &class.super_class else {
                return Ok(hierarchy);
            };
            class = self.get_class(superclass)?;
        }
    }

    fn is_subclass(&self, class: Rc<JClass>, name: &str) -> anyhow::Result<bool> {
        Ok(self
            .class_hierarchy(class)?
            .iter()
            .any(|class| class.this_class.as_str() == name))
    }

    fn implements_interface(&self, class: Rc<JClass>, name: &str) -> anyhow::Result<bool> {
        let mut pending: Vec<_> = self
            .class_hierarchy(class)?
            .iter()
            .flat_map(|class| class.interfaces.iter().cloned())
            .collect();
        let mut visited = std::collections::HashSet::new();
        while let Some(interface) = pending.pop() {
            if interface.as_str() == name {
                return Ok(true);
            }
            if visited.insert(Rc::clone(&interface))
                && let Some(class) = self.classes.get(interface.as_str())
            {
                pending.extend(class.interfaces.iter().cloned());
            }
        }
        Ok(false)
    }

    fn reference_class(&self, reference: u32) -> anyhow::Result<Rc<JClass>> {
        match self.object(reference)? {
            HeapObject::Instance(instance) => Ok(Rc::clone(&instance.class)),
            HeapObject::String(_) => self.get_class("java/lang/String"),
            HeapObject::ReferenceArray(_) | HeapObject::PrimitiveArray(..) => {
                self.get_class("java/lang/Object")
            }
        }
    }

    pub(super) fn new_java_exception(&mut self, name: &str) -> anyhow::Error {
        match self
            .get_class(name)
            .and_then(|class| self.new_instance(class))
        {
            Ok(reference) => JavaException {
                reference,
                class: name.into(),
            }
            .into(),
            Err(error) => error,
        }
    }

    fn nonnull(&mut self, reference: u32) -> anyhow::Result<u32> {
        if reference == 0 {
            return Err(self.new_java_exception("java/lang/NullPointerException"));
        }
        Ok(reference)
    }

    pub(super) fn new_instance(&mut self, class: Rc<JClass>) -> anyhow::Result<u32> {
        anyhow::ensure!(
            class.access_flags & (acc_class::ABSTRACT | acc_class::INTERFACE) == 0,
            "cannot instantiate {}",
            class.this_class
        );
        if class.this_class.as_str() == "java/lang/String" {
            return self.new_string(String::new());
        }
        let mut fields = HashMap::new();
        for declaring_class in self.class_hierarchy(Rc::clone(&class))? {
            for field in declaring_class.fields.values() {
                if field.access_flags & acc_field::STATIC == 0 {
                    // Zero slots represent the JVM default for all field types.
                    fields.insert(
                        (
                            Rc::clone(&declaring_class.this_class),
                            field.name_desc.clone(),
                        ),
                        FieldSlots {
                            values: [0; 2],
                            is_reference: field.jtype.is_reference(),
                        },
                    );
                }
            }
        }
        self.allocate(HeapObject::Instance(Instance { class, fields }))
    }

    fn resolve_field(
        &self,
        cp: &ConstantPool,
        index: u16,
    ) -> anyhow::Result<(InstanceFieldKey, Rc<FieldInfo>)> {
        let (class, name, descriptor) = cp.get_field(index)?;
        let signature = format!("{name}{descriptor}");
        for declaring_class in self.class_hierarchy(self.get_class(&class)?)? {
            if let Some(field) = declaring_class.fields.get(&signature) {
                return Ok((
                    (Rc::clone(&declaring_class.this_class), signature),
                    Rc::clone(field),
                ));
            }
        }
        anyhow::bail!("field {class}.{signature} not found")
    }

    fn resolve_method(
        &self,
        class: Rc<JClass>,
        signature: &str,
    ) -> anyhow::Result<(Rc<JClass>, Rc<MethodInfo>)> {
        for candidate in self.class_hierarchy(class)? {
            if let Some(method) = candidate.methods.get(signature) {
                let method = Rc::clone(method);
                return Ok((candidate, method));
            }
        }
        anyhow::bail!("method {signature} not found in class hierarchy")
    }

    fn select_virtual_method(
        &self,
        receiver: Rc<JClass>,
        declaring_class: Rc<JClass>,
        resolved: Rc<MethodInfo>,
    ) -> anyhow::Result<(Rc<JClass>, Rc<MethodInfo>)> {
        if resolved.access_flags & acc_method::PRIVATE != 0 {
            return Ok((declaring_class, resolved));
        }
        let same_package = |left: &JClass, right: &JClass| {
            left.this_class.rsplit_once('/').map(|(package, _)| package)
                == right
                    .this_class
                    .rsplit_once('/')
                    .map(|(package, _)| package)
        };
        // Walk from the declaring class toward the receiver so an override can
        // make a package-private method visible to subclasses in other packages.
        let mut hierarchy = self.class_hierarchy(receiver)?;
        let declaring_index = hierarchy
            .iter()
            .position(|class| class.this_class == declaring_class.this_class)
            .context("resolved method is not in receiver hierarchy")?;
        hierarchy.truncate(declaring_index);
        let mut selected = (declaring_class, resolved);
        for candidate in hierarchy.into_iter().rev() {
            if let Some(method) = candidate.methods.get(&selected.1.name_desc)
                && method.access_flags & (acc_method::STATIC | acc_method::PRIVATE) == 0
                && (selected.1.access_flags & (acc_method::PUBLIC | acc_method::PROTECTED) != 0
                    || same_package(&selected.0, &candidate))
            {
                let method = Rc::clone(method);
                selected = (candidate, method);
            }
        }
        Ok(selected)
    }

    pub(super) fn instance_field_slots(
        &mut self,
        reference: u32,
        key: &InstanceFieldKey,
    ) -> anyhow::Result<&mut [u32; 2]> {
        let object = self
            .heap
            .get_mut(Self::object_index(reference)?)
            .and_then(Option::as_mut)
            .context("invalid heap reference")?;
        let HeapObject::Instance(instance) = object else {
            anyhow::bail!("reference is not a class instance");
        };
        instance
            .fields
            .get_mut(key)
            .map(|field| &mut field.values)
            .context("field is not in receiver")
    }

    pub(super) fn static_field_slots(
        &mut self,
        class: &str,
        name_desc: &str,
    ) -> anyhow::Result<&mut [u32; 2]> {
        self.class_rt
            .get_mut(class)
            .context("class runtime info not found")?
            .static_fields
            .get_mut(name_desc)
            .map(|field| &mut field.values)
            .context("static field has no storage")
    }

    /// Intern a string. Retain the result if the host keeps it across ticks.
    pub fn intern_string(&mut self, text: Rc<String>) -> anyhow::Result<u32> {
        if let Some(reference) = self.strings.get(&text) {
            return Ok(*reference);
        }
        let reference = self.allocate(HeapObject::String(Rc::clone(&text)))?;
        self.strings.insert(text, reference);
        Ok(reference)
    }

    pub(super) fn new_string(&mut self, text: String) -> anyhow::Result<u32> {
        self.allocate(HeapObject::String(Rc::new(text)))
    }

    pub fn get_string(&self, reference: u32) -> anyhow::Result<&str> {
        match self.object(reference)? {
            HeapObject::String(text) => Ok(text.as_str()),
            _ => anyhow::bail!("reference is not a string"),
        }
    }

    pub fn set_applet_parameter(&mut self, name: &str, value: &str) {
        self.applet_parameters
            .insert(name.into(), Rc::new(value.into()));
    }

    /// Build a Java argument array. Retain it if the host keeps it across ticks.
    pub fn string_array(&mut self, args: &[String]) -> anyhow::Result<u32> {
        let elements = args
            .iter()
            .map(|arg| self.intern_string(Rc::new(arg.clone())))
            .collect::<anyhow::Result<Vec<_>>>()?;
        self.allocate(HeapObject::ReferenceArray(elements))
    }

    fn array_length(&mut self, slot: u32) -> anyhow::Result<usize> {
        usize::try_from(slot as i32)
            .map_err(|_| self.new_java_exception("java/lang/NegativeArraySizeException"))
    }

    fn zeroed_slots(count: usize) -> anyhow::Result<Vec<u32>> {
        let mut slots = Vec::new();
        slots.try_reserve_exact(count)?;
        slots.resize(count, 0);
        Ok(slots)
    }

    fn new_primitive_array(&mut self, element: JType, length: usize) -> anyhow::Result<u32> {
        let count = length
            .checked_mul(element.slot_count())
            .context("primitive array slot count overflow")?;
        self.allocate(HeapObject::PrimitiveArray(
            element,
            Self::zeroed_slots(count)?,
        ))
    }

    fn new_multi_array(&mut self, array_type: &JType, lengths: &[usize]) -> anyhow::Result<u32> {
        let (&length, remaining) = lengths.split_first().unwrap();
        if array_type.array_dim == 1 && !matches!(array_type.ctype, JComponentType::Object(_)) {
            return self.new_primitive_array(JType::scalar_of(array_type.ctype.clone()), length);
        }
        let mut elements = Self::zeroed_slots(length)?;
        if !remaining.is_empty() {
            let element = JType::array_of(array_type.ctype.clone(), array_type.array_dim - 1);
            for reference in &mut elements {
                *reference = self.new_multi_array(&element, remaining)?;
            }
        }
        self.allocate(HeapObject::ReferenceArray(elements))
    }

    fn access_array_slot(
        &mut self,
        reference: u32,
        index: u32,
        component: Option<JComponentType>,
        store: Option<u32>,
    ) -> anyhow::Result<u32> {
        let reference = self.nonnull(reference)?;
        let object_index = Self::object_index(reference)?;
        let index = index as usize;
        let object = self
            .heap
            .get_mut(object_index)
            .and_then(Option::as_mut)
            .context("invalid heap reference")?;
        let (elements, store) = match (object, component) {
            (HeapObject::ReferenceArray(elements), None) => (elements, store),
            (HeapObject::PrimitiveArray(element, elements), Some(component))
                if element.ctype == component
                    // baload and bastore also operate on boolean arrays.
                    || (component == JComponentType::Byte
                        && element.ctype == JComponentType::Boolean) =>
            {
                (elements, store.map(|value| element.narrow_slot(value)))
            }
            _ => anyhow::bail!("array element type does not match instruction"),
        };
        let Some(slot) = elements.get_mut(index) else {
            return Err(self.new_java_exception("java/lang/ArrayIndexOutOfBoundsException"));
        };
        if let Some(value) = store {
            *slot = value;
        }
        Ok(*slot)
    }

    pub fn bind_native<F>(&mut self, class: &str, method: &str, function: F)
    where
        F: Fn(&mut JVM, &[u32]) -> anyhow::Result<()> + 'static,
    {
        self.bind_native_return(class, method, move |vm, args| {
            function(vm, args)?;
            Ok(JavaReturn::Void)
        });
    }

    pub fn bind_native_return<F>(&mut self, class: &str, method: &str, function: F)
    where
        F: Fn(&mut JVM, &[u32]) -> anyhow::Result<JavaReturn> + 'static,
    {
        self.bind_native_effect(class, method, move |vm, _, args| {
            function(vm, args).map(NativeOutcome::Return)
        });
    }

    pub(super) fn bind_native_effect<F>(&mut self, class: &str, method: &str, function: F)
    where
        F: Fn(&mut JVM, &mut JThreadContext, &[u32]) -> anyhow::Result<NativeOutcome> + 'static,
    {
        self.native_methods
            .insert((class.into(), method.into()), Rc::new(function));
    }

    /// Queue a host entry. A lifecycle callback can defer the threads it
    /// spawns until the callback returns or first blocks.
    pub fn invoke_static(
        &mut self,
        cls: Rc<JClass>,
        method: Rc<MethodInfo>,
        args: &[u32],
        defer_spawned_threads: bool,
    ) -> anyhow::Result<ThreadId> {
        anyhow::ensure!(
            args.len() == Self::argument_slots(&method, true)?,
            "incorrect argument slot count"
        );
        self.queue_entry(cls, method, args, true, defer_spawned_threads)
    }

    /// Queue class initialization and a constructor. Use the reference once
    /// the corresponding thread finishes successfully. Retain the reference
    /// before ticking if the host needs it after the constructor completes.
    pub fn construct(
        &mut self,
        class: &str,
        descriptor: &str,
        args: &[u32],
    ) -> anyhow::Result<(u32, ThreadId)> {
        let class = self.get_class(class)?;
        let method = class.get_method(&format!("<init>{descriptor}"))?;
        anyhow::ensure!(
            method.return_slots() == 0 && args.len() + 1 == Self::argument_slots(&method, false)?,
            "invalid constructor signature or arguments"
        );
        let reference = self.new_instance(Rc::clone(&class))?;
        let locals: Vec<_> = std::iter::once(reference)
            .chain(args.iter().copied())
            .collect();
        let thread = self.queue_entry(class, method, &locals, true, true)?;
        Ok((reference, thread))
    }

    /// Queue an instance callback using the receiver's runtime class.
    pub fn invoke_instance(
        &mut self,
        receiver: u32,
        signature: &str,
        args: &[u32],
        defer_spawned_threads: bool,
    ) -> anyhow::Result<ThreadId> {
        anyhow::ensure!(!signature.starts_with('<'), "invalid instance callback");
        let receiver = self.nonnull(receiver)?;
        let (class, method) = self.resolve_method(self.reference_class(receiver)?, signature)?;
        anyhow::ensure!(
            args.len() + 1 == Self::argument_slots(&method, false)?,
            "incorrect argument slot count"
        );
        let locals: Vec<_> = std::iter::once(receiver)
            .chain(args.iter().copied())
            .collect();
        self.queue_entry(class, method, &locals, false, defer_spawned_threads)
    }

    fn queue_entry(
        &mut self,
        class: Rc<JClass>,
        method: Rc<MethodInfo>,
        args: &[u32],
        initialize: bool,
        defer_spawned_threads: bool,
    ) -> anyhow::Result<ThreadId> {
        let mut th = self.new_thread(class, method, args, initialize)?;
        th.deferred_threads = defer_spawned_threads.then(Vec::new);
        let id = th.id;
        self.ready_threads.push_back(th);
        Ok(id)
    }

    pub(super) fn start_thread(
        &mut self,
        caller: &mut JThreadContext,
        target: u32,
    ) -> anyhow::Result<()> {
        if target != 0 {
            let (class, method) = self.resolve_method(self.reference_class(target)?, "run()V")?;
            anyhow::ensure!(
                Self::argument_slots(&method, false)? == 1
                    && method.access_flags & acc_method::PUBLIC != 0,
                "invalid Runnable.run method"
            );
            let thread = self.new_thread(class, method, &[target], false)?;
            if let Some(deferred) = &mut caller.deferred_threads {
                deferred.push(thread);
            } else {
                self.ready_threads.push_back(thread);
            }
        }
        Ok(())
    }

    fn new_thread(
        &mut self,
        class: Rc<JClass>,
        method: Rc<MethodInfo>,
        args: &[u32],
        initialize: bool,
    ) -> anyhow::Result<JThreadContext> {
        self.next_thread_id = self
            .next_thread_id
            .checked_add(1)
            .context("thread ID overflow")?;
        let mut thread = JThreadContext::new(ThreadId(self.next_thread_id));
        thread.entry = Some(EntryCall {
            class,
            method,
            args: args.to_vec(),
            initialize,
        });
        Ok(thread)
    }

    fn argument_slots(method: &MethodInfo, is_static: bool) -> anyhow::Result<usize> {
        anyhow::ensure!(
            (method.access_flags & acc_method::STATIC != 0) == is_static,
            "method static flag does not match invocation"
        );
        Ok(method
            .param_types
            .iter()
            .map(JType::slot_count)
            .sum::<usize>()
            + usize::from(!is_static))
    }

    /// A native call returns an outcome. A Java call pushes a frame.
    fn invoke_method(
        &mut self,
        th: &mut JThreadContext,
        cls: Rc<JClass>,
        method: Rc<MethodInfo>,
        locals: &[u32],
    ) -> anyhow::Result<Option<NativeOutcome>> {
        if method.access_flags & acc_method::NATIVE != 0 {
            let function = self
                .native_methods
                .get(&(cls.this_class.to_string(), method.name_desc.clone()))
                .context("native method is not bound")?
                .clone();
            let result = function(self, th, locals)?;
            let slots = match &result {
                NativeOutcome::Return(value) => value.slots().len(),
                NativeOutcome::Sleep(_) => 0,
            };
            anyhow::ensure!(
                slots == method.return_slots(),
                "incorrect native return slot count"
            );
            return Ok(Some(result));
        }
        let MethodBody::Java(code) = &method.method_body else {
            anyhow::bail!("no code");
        };
        anyhow::ensure!(
            locals.len() <= code.max_locals as usize,
            "arguments exceed max_locals"
        );
        let frame = th.new_frame(cls, Rc::clone(&method))?;
        let base = frame.range.start as usize;
        for (destination, (&bits, is_reference)) in th.stack[base..]
            .iter_mut()
            .zip(locals.iter().zip(method.argument_references()))
        {
            *destination = Slot::typed(bits, is_reference);
        }
        Ok(None)
    }

    /// Run one Java thread for at most `budget` bytecode instructions.
    /// The host supplies a monotonic clock and arranges any timer or next task.
    /// After a `Finished` event, call again to advance the other threads.
    /// Retain a returned object if the host needs it across subsequent ticks.
    pub fn tick(&mut self, now: impl FnMut() -> Duration, budget: usize) -> RunStatus {
        let was_in_tick = std::mem::replace(&mut self.in_tick, true);
        if !was_in_tick {
            self.collect_if_needed();
        }
        let status = self.run_tick(now, budget);
        self.in_tick = was_in_tick;
        status
    }

    fn run_tick(&mut self, mut now: impl FnMut() -> Duration, mut budget: usize) -> RunStatus {
        let current_time = now();
        self.ready_threads.extend(
            self.sleeping_threads
                .extract_if(.., |(deadline, _)| *deadline <= current_time)
                .map(|(_, thread)| thread),
        );
        let Some(mut th) = self.ready_threads.pop_front() else {
            return self.scheduler_status();
        };
        while budget != 0 {
            let step = self.advance_thread(&mut th, &mut budget);
            match step {
                Ok(ThreadStep::Continue) => {}
                Ok(ThreadStep::Sleep(duration)) => {
                    self.publish_deferred_threads(&mut th);
                    self.sleeping_threads
                        .push((now().saturating_add(duration), th));
                    return self.scheduler_status();
                }
                Ok(ThreadStep::WaitForClass(class)) => {
                    self.publish_deferred_threads(&mut th);
                    self.class_waiters.entry(class).or_default().push(th);
                    return self.scheduler_status();
                }
                Ok(ThreadStep::Finished) => {
                    debug_assert!(th.stack.is_empty());
                    self.publish_deferred_threads(&mut th);
                    return RunStatus::Finished(th.id, Ok(th.entry_result));
                }
                Err(error) => {
                    let location = th.frames.last().map(|frame| {
                        (
                            Rc::clone(&frame.class),
                            Rc::clone(&frame.method),
                            frame.instruction_pc,
                        )
                    });
                    if let Err(error) = self.handle_thread_error(&mut th, error) {
                        for initializer in th.initializers.drain(..).rev() {
                            self.complete_initialization(
                                &initializer.class,
                                Initialization::Failed,
                            );
                        }
                        self.publish_deferred_threads(&mut th);
                        let error = match location {
                            Some((class, method, pc)) => error.context(format!(
                                "{}.{} at bytecode {pc}",
                                class.this_class, method.name_desc
                            )),
                            None => error,
                        };
                        return RunStatus::Finished(th.id, Err(error));
                    }
                }
            }
        }
        self.ready_threads.push_back(th);
        RunStatus::Ready
    }

    fn scheduler_status(&self) -> RunStatus {
        if !self.ready_threads.is_empty() {
            RunStatus::Ready
        } else if let Some(deadline) = self.sleeping_threads.iter().map(|(until, _)| *until).min() {
            RunStatus::WaitingUntil(deadline)
        } else if self.class_waiters.is_empty() {
            RunStatus::Idle
        } else {
            RunStatus::Blocked
        }
    }

    fn publish_deferred_threads(&mut self, th: &mut JThreadContext) {
        if let Some(deferred) = th.deferred_threads.take() {
            self.ready_threads.extend(deferred);
        }
    }

    fn advance_thread(
        &mut self,
        th: &mut JThreadContext,
        budget: &mut usize,
    ) -> anyhow::Result<ThreadStep> {
        if th.at_initializer_boundary() {
            return self.advance_initializer(th);
        }
        if !th.frames.is_empty() {
            return self.resume_frame(th, budget);
        }
        let Some(entry) = &th.entry else {
            return Ok(ThreadStep::Finished);
        };
        if entry.initialize && self.initialization_needed(th.id, &entry.class)? {
            let class = Rc::clone(&entry.class);
            return Ok(self
                .request_initialization(th, class)?
                .unwrap_or(ThreadStep::Continue));
        }
        let entry = th.entry.take().unwrap();
        self.apply_call(th, entry.class, entry.method, &entry.args)
    }

    fn apply_call(
        &mut self,
        th: &mut JThreadContext,
        class: Rc<JClass>,
        method: Rc<MethodInfo>,
        args: &[u32],
    ) -> anyhow::Result<ThreadStep> {
        let is_reference = method.returns_reference();
        match self.invoke_method(th, class, method, args)? {
            Some(NativeOutcome::Sleep(duration)) => Ok(ThreadStep::Sleep(duration)),
            Some(NativeOutcome::Return(value)) => {
                th.accept_return(value, is_reference)?;
                Ok(ThreadStep::Continue)
            }
            None => Ok(ThreadStep::Continue),
        }
    }

    fn resume_frame(
        &mut self,
        th: &mut JThreadContext,
        budget: &mut usize,
    ) -> anyhow::Result<ThreadStep> {
        let frame = th.frames.last_mut().unwrap();
        let result = self.run_internal(th.id, &mut th.stack, frame, budget)?;
        match result {
            ExecOpResult::Return(value) => {
                let is_reference = frame.method.returns_reference();
                th.discard_frame();
                if !th.at_initializer_boundary() {
                    th.accept_return(value, is_reference)?;
                }
            }
            ExecOpResult::Initialize(class) => {
                // Retry the active-use opcode after initialization completes.
                frame.pc = frame.instruction_pc;
                if let Some(wait) = self.request_initialization(th, class)? {
                    return Ok(wait);
                }
            }
            ExecOpResult::Invoke(class, method, locals) => {
                return self.apply_call(th, class, method, &locals);
            }
            ExecOpResult::Continue => {}
        }
        Ok(ThreadStep::Continue)
    }

    fn handle_thread_error(
        &mut self,
        th: &mut JThreadContext,
        mut error: anyhow::Error,
    ) -> anyhow::Result<()> {
        while let Some(initializer) = th.initializers.last() {
            let depth = initializer.depth;
            if let Some(exception) = error.downcast_ref::<JavaException>()
                && self.catch_exception(th, depth, exception)?
            {
                return Ok(());
            }
            while th.frames.len() > depth {
                th.discard_frame();
            }
            let initializer = th.initializers.pop().unwrap();
            self.complete_initialization(&initializer.class, Initialization::Failed);
            if let Some(exception) = error.downcast_ref::<JavaException>()
                && !self.is_subclass(
                    self.reference_class(exception.reference)?,
                    "java/lang/Error",
                )?
            {
                error = self.new_java_exception("java/lang/ExceptionInInitializerError");
            }
        }
        if let Some(exception) = error.downcast_ref::<JavaException>()
            && self.catch_exception(th, 0, exception)?
        {
            return Ok(());
        }
        Err(error)
    }

    fn catch_exception(
        &self,
        th: &mut JThreadContext,
        depth: usize,
        exception: &JavaException,
    ) -> anyhow::Result<bool> {
        let exception_class = self.reference_class(exception.reference)?;
        let hierarchy = self.class_hierarchy(exception_class)?;
        while th.frames.len() > depth {
            let frame = th.frames.last_mut().unwrap();
            let code = frame.code()?;
            let max_locals = code.max_locals;
            for entry in &code.exception_table {
                if !(u32::from(entry.start_pc)..u32::from(entry.end_pc))
                    .contains(&frame.instruction_pc)
                {
                    continue;
                }
                if entry.catch_type != 0 {
                    let name = frame.class.constant_pool.get_class(entry.catch_type)?;
                    if !hierarchy.iter().any(|class| class.this_class == name) {
                        continue;
                    }
                }
                anyhow::ensure!(
                    (entry.handler_pc as usize) < code.code.len(),
                    "invalid exception handler"
                );
                frame.pc = u32::from(entry.handler_pc);
                frame.sp = u32::from(max_locals);
                frame.push_slot(&mut th.stack, Slot::Reference(exception.reference))?;
                return Ok(true);
            }
            th.discard_frame();
        }
        Ok(false)
    }

    fn run_internal(
        &mut self,
        thread: ThreadId,
        stack: &mut [Slot],
        frame: &mut JStackFrame,
        budget: &mut usize,
    ) -> anyhow::Result<ExecOpResult> {
        while *budget != 0 {
            *budget -= 1;
            let code = match &frame.method.method_body {
                MethodBody::Java(code) => &code.code,
                _ => anyhow::bail!("method has no executable Java code"),
            };
            let pc = frame.pc;
            frame.instruction_pc = pc;
            let (op, len) = op::next_op_at(code, pc as usize)?;
            frame.pc += len as u32;
            // Branch offsets are relative to the opcode, not the following instruction.
            let op = match op {
                op::Op::Goto { branch } => {
                    frame.branch(pc, i32::from(branch))?;
                    continue;
                }
                op::Op::IfIcmpeq { branch }
                | op::Op::IfIcmpne { branch }
                | op::Op::IfIcmplt { branch }
                | op::Op::IfIcmpge { branch }
                | op::Op::IfIcmpgt { branch }
                | op::Op::IfIcmple { branch } => {
                    let right = frame.pop(stack)? as i32;
                    let left = frame.pop(stack)? as i32;
                    let take = match op {
                        op::Op::IfIcmpeq { .. } => left == right,
                        op::Op::IfIcmpne { .. } => left != right,
                        op::Op::IfIcmplt { .. } => left < right,
                        op::Op::IfIcmpge { .. } => left >= right,
                        op::Op::IfIcmpgt { .. } => left > right,
                        _ => left <= right,
                    };
                    if take {
                        frame.branch(pc, i32::from(branch))?;
                    }
                    continue;
                }
                op::Op::Ifnull { branch } | op::Op::Ifnonnull { branch } => {
                    let reference = frame.pop(stack)?;
                    if (reference == 0) == matches!(op, op::Op::Ifnull { .. }) {
                        frame.branch(pc, i32::from(branch))?;
                    }
                    continue;
                }
                op::Op::Ifeq { branch }
                | op::Op::Ifne { branch }
                | op::Op::Iflt { branch }
                | op::Op::Ifge { branch }
                | op::Op::Ifgt { branch }
                | op::Op::Ifle { branch } => {
                    let value = frame.pop(stack)? as i32;
                    let take = match op {
                        op::Op::Ifeq { .. } => value == 0,
                        op::Op::Ifne { .. } => value != 0,
                        op::Op::Iflt { .. } => value < 0,
                        op::Op::Ifge { .. } => value >= 0,
                        op::Op::Ifgt { .. } => value > 0,
                        _ => value <= 0,
                    };
                    if take {
                        frame.branch(pc, i32::from(branch))?;
                    }
                    continue;
                }
                op::Op::Tableswitch {
                    default,
                    low,
                    high,
                    jump_offsets,
                } => {
                    let key = frame.pop(stack)? as i32;
                    let offset = if (low..=high).contains(&key) {
                        jump_offsets[(i64::from(key) - i64::from(low)) as usize]
                    } else {
                        default
                    };
                    frame.branch(pc, offset)?;
                    continue;
                }
                op::Op::Lookupswitch {
                    default,
                    match_offsets,
                    ..
                } => {
                    let key = frame.pop(stack)? as i32;
                    let offset = match_offsets
                        .iter()
                        .find_map(|&(value, offset)| (key == value).then_some(offset))
                        .unwrap_or(default);
                    frame.branch(pc, offset)?;
                    continue;
                }
                op => op,
            };
            let result = self.exec_op(thread, stack, frame, op)?;
            if !matches!(result, ExecOpResult::Continue) {
                return Ok(result);
            }
        }
        Ok(ExecOpResult::Continue)
    }
}

enum ThreadStep {
    Continue,
    Sleep(Duration),
    WaitForClass(Rc<String>),
    Finished,
}

enum ExecOpResult {
    Continue,
    Return(JavaReturn),
    Initialize(Rc<JClass>),
    /// Invoke a new method.
    Invoke(Rc<JClass>, Rc<MethodInfo>, Vec<u32>),
}

impl JVM {
    fn load_literal(
        &mut self,
        stack: &mut [Slot],
        frame: &mut JStackFrame,
        index: u16,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            frame.range.start + frame.sp < frame.range.end,
            "operand stack overflow"
        );
        let slot = match frame.class.constant_pool.get(index)? {
            ConstInfo::Integer { bytes } => Slot::Primitive(*bytes as u32),
            ConstInfo::Float { bytes } => Slot::Primitive(bytes.to_bits()),
            ConstInfo::String { string } => Slot::Reference(self.intern_string(Rc::clone(string))?),
            value => anyhow::bail!("unsupported ldc constant: {value:?}"),
        };
        frame.push_slot(stack, slot)
    }

    fn exec_invoke(
        &mut self,
        thread: ThreadId,
        stack: &[Slot],
        frame: &mut JStackFrame,
        op: op::Op,
        index: u16,
    ) -> anyhow::Result<ExecOpResult> {
        use op::Op;
        let is_interface = matches!(op, Op::Invokeinterface { .. });
        let (class, name, descriptor) = match frame.class.constant_pool.get(index)? {
            ConstInfo::Methodref {
                class,
                name,
                descriptor,
            } if !is_interface => (class, name, descriptor),
            ConstInfo::InterfaceMethodref {
                class,
                name,
                descriptor,
            } if is_interface => (class, name, descriptor),
            _ if is_interface => anyhow::bail!("constant is not an interface method reference"),
            _ => anyhow::bail!("constant is not a class method reference"),
        };
        let symbolic_class = self.get_class(class)?;
        let symbolic_name = symbolic_class.this_class.as_str();
        if is_interface {
            anyhow::ensure!(
                symbolic_class.access_flags & acc_class::INTERFACE != 0,
                "{class} is not an interface"
            );
        }
        let signature = format!("{name}{descriptor}");
        let (declaring_class, method) = if matches!(op, Op::InvokeSpecial { .. }) {
            anyhow::ensure!(
                name.as_str() == "<init>",
                "invokespecial only supports constructors"
            );
            (
                Rc::clone(&symbolic_class),
                symbolic_class.get_method(&signature)?,
            )
        } else {
            self.resolve_method(Rc::clone(&symbolic_class), &signature)?
        };
        let is_static = matches!(op, Op::InvokeStatic { .. });
        let count = Self::argument_slots(&method, is_static)?;
        if let Op::Invokeinterface { count: encoded, .. } = op {
            anyhow::ensure!(
                usize::from(encoded) == count,
                "invalid invokeinterface argument count"
            );
        }
        if is_static && self.initialization_needed(thread, &declaring_class)? {
            return Ok(ExecOpResult::Initialize(declaring_class));
        }
        let mut locals = vec![0; count];
        for slot in locals.iter_mut().rev() {
            *slot = frame.pop(stack)?;
        }
        if is_static {
            return Ok(ExecOpResult::Invoke(declaring_class, method, locals));
        }

        let receiver = self.nonnull(locals[0])?;
        let receiver_class = self.reference_class(receiver)?;
        let (target_class, target_method) = if is_interface {
            anyhow::ensure!(
                self.implements_interface(Rc::clone(&receiver_class), symbolic_name)?,
                "receiver does not implement {symbolic_name}"
            );
            let target = self.resolve_method(receiver_class, &signature)?;
            let flags = target.1.access_flags;
            anyhow::ensure!(
                flags & (acc_method::PUBLIC | acc_method::STATIC | acc_method::ABSTRACT)
                    == acc_method::PUBLIC,
                "interface method {signature} has no public instance implementation"
            );
            target
        } else {
            anyhow::ensure!(
                self.is_subclass(Rc::clone(&receiver_class), symbolic_name)?,
                "receiver does not belong to the referenced class hierarchy"
            );
            if matches!(op, Op::InvokeVirtual { .. }) {
                self.select_virtual_method(receiver_class, declaring_class, method)?
            } else {
                (declaring_class, method)
            }
        };
        Ok(ExecOpResult::Invoke(target_class, target_method, locals))
    }

    fn exec_op(
        &mut self,
        thread: ThreadId,
        stack: &mut [Slot],
        frame: &mut JStackFrame,
        op: op::Op,
    ) -> anyhow::Result<ExecOpResult> {
        use op::Op;
        let cls = &frame.class;

        let res = match op {
            Op::Ldc { index } => {
                self.load_literal(stack, frame, u16::from(index))?;
                ExecOpResult::Continue
            }
            Op::LdcW { index } => {
                self.load_literal(stack, frame, index)?;
                ExecOpResult::Continue
            }
            Op::Ldc2W { index } => {
                let bits = match cls.constant_pool.get(index)? {
                    ConstInfo::Long { bytes } => *bytes as u64,
                    ConstInfo::Double { bytes } => bytes.to_bits(),
                    _ => anyhow::bail!("invalid ldc2_w constant"),
                };
                frame.push_wide(stack, bits)?;
                ExecOpResult::Continue
            }
            Op::Nop => ExecOpResult::Continue,
            Op::GetStatic { index } | Op::PutStatic { index } => {
                let (key, field) = self.resolve_field(&cls.constant_pool, index)?;
                anyhow::ensure!(
                    field.access_flags & acc_field::STATIC != 0,
                    "field is not static"
                );
                let declaring_class = self.get_class(&key.0)?;
                if self.initialization_needed(thread, &declaring_class)? {
                    return Ok(ExecOpResult::Initialize(declaring_class));
                }
                let slots = self
                    .class_rt
                    .get_mut(key.0.as_str())
                    .unwrap()
                    .static_fields
                    .get_mut(&key.1)
                    .context("static field has no storage")?;
                if matches!(op, Op::GetStatic { .. }) {
                    frame.push_field(stack, &field.jtype, &slots.values)?;
                } else {
                    if field.access_flags & acc_field::FINAL != 0 {
                        anyhow::ensure!(
                            key.0 == cls.this_class && frame.method.name.as_str() == "<clinit>",
                            "final static field can only be written in its class initializer"
                        );
                    }
                    slots.values = frame.pop_field(stack, &field.jtype)?;
                }
                ExecOpResult::Continue
            }
            Op::AconstNull => {
                frame.push_slot(stack, Slot::Reference(0))?;
                ExecOpResult::Continue
            }
            Op::IconstM1
            | Op::Iconst0
            | Op::Iconst1
            | Op::Iconst2
            | Op::Iconst3
            | Op::Iconst4
            | Op::Iconst5 => {
                let value = match op {
                    Op::IconstM1 => -1i32,
                    Op::Iconst1 => 1,
                    Op::Iconst2 => 2,
                    Op::Iconst3 => 3,
                    Op::Iconst4 => 4,
                    Op::Iconst5 => 5,
                    _ => 0,
                };
                frame.push(stack, value as u32)?;
                ExecOpResult::Continue
            }
            Op::Bipush { byte } => {
                frame.push(stack, i32::from(byte as i8) as u32)?;
                ExecOpResult::Continue
            }
            Op::Sipush { bytes } => {
                frame.push(stack, i32::from(bytes as i16) as u32)?;
                ExecOpResult::Continue
            }
            Op::Dup => {
                let value = frame.peek(stack)?;
                frame.push_slot(stack, value)?;
                ExecOpResult::Continue
            }
            Op::Dup2 => {
                let top = frame.pop_slot(stack)?;
                let second = frame.pop_slot(stack)?;
                // A single category 2 value and a pair of category 1 values both use two slots.
                for slot in [second, top, second, top] {
                    frame.push_slot(stack, slot)?;
                }
                ExecOpResult::Continue
            }
            Op::Dup2X1 => {
                let top = frame.pop_slot(stack)?;
                let second = frame.pop_slot(stack)?;
                let third = frame.pop_slot(stack)?;
                // The duplicated value or pair occupies two slots in both forms.
                for slot in [second, top, third, second, top] {
                    frame.push_slot(stack, slot)?;
                }
                ExecOpResult::Continue
            }
            Op::Pop => {
                frame.pop(stack)?;
                ExecOpResult::Continue
            }
            Op::Iadd | Op::Isub | Op::Imul => {
                let right = frame.pop(stack)?;
                let left = frame.pop(stack)?;
                let value = match op {
                    Op::Iadd => left.wrapping_add(right),
                    Op::Imul => left.wrapping_mul(right),
                    _ => left.wrapping_sub(right),
                };
                frame.push(stack, value)?;
                ExecOpResult::Continue
            }
            Op::Idiv | Op::Irem => {
                let divisor = frame.pop(stack)? as i32;
                let dividend = frame.pop(stack)? as i32;
                if divisor == 0 {
                    return Err(self.new_java_exception("java/lang/ArithmeticException"));
                }
                let value = if matches!(op, Op::Idiv) {
                    dividend.wrapping_div(divisor)
                } else {
                    dividend.wrapping_rem(divisor)
                };
                frame.push(stack, value as u32)?;
                ExecOpResult::Continue
            }
            Op::Fmul | Op::Fdiv => {
                let right = f32::from_bits(frame.pop(stack)?);
                let left = f32::from_bits(frame.pop(stack)?);
                let result = if matches!(op, Op::Fmul) {
                    left * right
                } else {
                    left / right
                };
                frame.push(stack, result.to_bits())?;
                ExecOpResult::Continue
            }
            Op::Dmul | Op::Ddiv => {
                let right = f64::from_bits(frame.pop_wide(stack)?);
                let left = f64::from_bits(frame.pop_wide(stack)?);
                let result = if matches!(op, Op::Dmul) {
                    left * right
                } else {
                    left / right
                };
                frame.push_wide(stack, result.to_bits())?;
                ExecOpResult::Continue
            }
            Op::Ineg | Op::I2S => {
                let value = frame.pop(stack)? as i32;
                let result = if matches!(op, Op::Ineg) {
                    value.wrapping_neg()
                } else {
                    i32::from(value as i16)
                };
                frame.push(stack, result as u32)?;
                ExecOpResult::Continue
            }
            Op::I2L => {
                let value = frame.pop(stack)? as i32;
                frame.push_wide(stack, i64::from(value) as u64)?;
                ExecOpResult::Continue
            }
            Op::I2F => {
                let value = frame.pop(stack)? as i32;
                frame.push(stack, (value as f32).to_bits())?;
                ExecOpResult::Continue
            }
            Op::I2D => {
                let value = frame.pop(stack)? as i32;
                frame.push_wide(stack, f64::from(value).to_bits())?;
                ExecOpResult::Continue
            }
            Op::F2D => {
                let value = f32::from_bits(frame.pop(stack)?);
                frame.push_wide(stack, f64::from(value).to_bits())?;
                ExecOpResult::Continue
            }
            Op::D2I => {
                let value = f64::from_bits(frame.pop_wide(stack)?);
                // Both Java and Rust truncate toward zero, saturate, and convert NaN to zero.
                frame.push(stack, (value as i32) as u32)?;
                ExecOpResult::Continue
            }
            Op::Iload0
            | Op::Iload1
            | Op::Iload2
            | Op::Iload3
            | Op::Aload0
            | Op::Aload1
            | Op::Aload2
            | Op::Aload3
            | Op::Iload { .. }
            | Op::Aload { .. } => {
                let index = match op {
                    Op::Iload { index } | Op::Aload { index } => u32::from(index),
                    Op::Iload1 | Op::Aload1 => 1,
                    Op::Iload2 | Op::Aload2 => 2,
                    Op::Iload3 | Op::Aload3 => 3,
                    _ => 0,
                };
                let slot = frame.local(index)?;
                frame.push_slot(stack, stack[slot])?;
                ExecOpResult::Continue
            }
            Op::Istore0
            | Op::Istore1
            | Op::Istore2
            | Op::Istore3
            | Op::Astore0
            | Op::Astore1
            | Op::Astore2
            | Op::Astore3
            | Op::Istore { .. }
            | Op::Astore { .. } => {
                let index = match op {
                    Op::Istore { index } | Op::Astore { index } => u32::from(index),
                    Op::Istore1 | Op::Astore1 => 1,
                    Op::Istore2 | Op::Astore2 => 2,
                    Op::Istore3 | Op::Astore3 => 3,
                    _ => 0,
                };
                let slot = frame.local(index)?;
                stack[slot] = frame.pop_slot(stack)?;
                ExecOpResult::Continue
            }
            Op::Iinc { index, constant } => {
                let slot = frame.local(index as u32)?;
                let value = (stack[slot].bits() as i32).wrapping_add(constant as i32);
                stack[slot] = Slot::Primitive(value as u32);
                ExecOpResult::Continue
            }
            Op::Dload { .. } | Op::Dload0 | Op::Dload1 | Op::Dload2 | Op::Dload3 => {
                let index = match op {
                    Op::Dload { index } => u32::from(index),
                    Op::Dload1 => 1,
                    Op::Dload2 => 2,
                    Op::Dload3 => 3,
                    _ => 0,
                };
                let high = frame.local(index + 1)?;
                let slots = [stack[high - 1].bits(), stack[high].bits()];
                for slot in slots {
                    frame.push(stack, slot)?;
                }
                ExecOpResult::Continue
            }
            Op::Dstore { .. } | Op::Dstore0 | Op::Dstore1 | Op::Dstore2 | Op::Dstore3 => {
                let index = match op {
                    Op::Dstore { index } => u32::from(index),
                    Op::Dstore1 => 1,
                    Op::Dstore2 => 2,
                    Op::Dstore3 => 3,
                    _ => 0,
                };
                let high = frame.local(index + 1)?;
                let upper = frame.pop(stack)?;
                let lower = frame.pop(stack)?;
                stack[high - 1] = Slot::Primitive(lower);
                stack[high] = Slot::Primitive(upper);
                ExecOpResult::Continue
            }
            Op::Arraylength => {
                let reference = self.nonnull(frame.pop(stack)?)?;
                let length = match self.object(reference)? {
                    HeapObject::ReferenceArray(elements) => elements.len(),
                    HeapObject::PrimitiveArray(element, elements) => {
                        elements.len() / element.slot_count()
                    }
                    _ => anyhow::bail!("reference is not an array"),
                };
                frame.push(stack, u32::try_from(length)?)?;
                ExecOpResult::Continue
            }
            Op::Aaload | Op::Iaload | Op::Baload | Op::Saload => {
                let index = frame.pop(stack)?;
                let reference = frame.pop(stack)?;
                let component = match op {
                    Op::Iaload => Some(JComponentType::Int),
                    Op::Baload => Some(JComponentType::Byte),
                    Op::Saload => Some(JComponentType::Short),
                    _ => None,
                };
                let is_reference = component.is_none();
                let value = self.access_array_slot(reference, index, component, None)?;
                frame.push_slot(stack, Slot::typed(value, is_reference))?;
                ExecOpResult::Continue
            }
            Op::Aastore | Op::Iastore | Op::Bastore | Op::Sastore => {
                let value = frame.pop(stack)?;
                let index = frame.pop(stack)?;
                let reference = frame.pop(stack)?;
                let component = match op {
                    Op::Iastore => Some(JComponentType::Int),
                    Op::Bastore => Some(JComponentType::Byte),
                    Op::Sastore => Some(JComponentType::Short),
                    _ => None,
                };
                self.access_array_slot(reference, index, component, Some(value))?;
                ExecOpResult::Continue
            }
            Op::Anewarray { index } => {
                cls.constant_pool.get_class(index)?;
                let length = self.array_length(frame.pop(stack)?)?;
                let reference =
                    self.allocate(HeapObject::ReferenceArray(Self::zeroed_slots(length)?))?;
                frame.push_slot(stack, Slot::Reference(reference))?;
                ExecOpResult::Continue
            }
            Op::Newarray { atype } => {
                let component = match atype {
                    4 => JComponentType::Boolean,
                    5 => JComponentType::Char,
                    6 => JComponentType::Float,
                    7 => JComponentType::Double,
                    8 => JComponentType::Byte,
                    9 => JComponentType::Short,
                    10 => JComponentType::Int,
                    11 => JComponentType::Long,
                    _ => anyhow::bail!("invalid newarray element type {atype}"),
                };
                let length = self.array_length(frame.pop(stack)?)?;
                let reference = self.new_primitive_array(JType::scalar_of(component), length)?;
                frame.push_slot(stack, Slot::Reference(reference))?;
                ExecOpResult::Continue
            }
            Op::Multianewarray { index, dimensions } => {
                let array_type = desc::parse_field_desc(&cls.constant_pool.get_class(index)?)?;
                let count = usize::from(dimensions);
                anyhow::ensure!(
                    count != 0 && count <= array_type.array_dim,
                    "invalid multianewarray dimensions"
                );
                let mut lengths = vec![0; count];
                for length in lengths.iter_mut().rev() {
                    *length = self.array_length(frame.pop(stack)?)?;
                }
                let reference = self.new_multi_array(&array_type, &lengths)?;
                frame.push_slot(stack, Slot::Reference(reference))?;
                ExecOpResult::Continue
            }
            Op::New { index } => {
                let class = self.get_class(&cls.constant_pool.get_class(index)?)?;
                if self.initialization_needed(thread, &class)? {
                    return Ok(ExecOpResult::Initialize(class));
                }
                let reference = self.new_instance(class)?;
                frame.push_slot(stack, Slot::Reference(reference))?;
                ExecOpResult::Continue
            }
            Op::GetField { index } => {
                let (key, field) = self.resolve_field(&cls.constant_pool, index)?;
                anyhow::ensure!(
                    field.access_flags & acc_field::STATIC == 0,
                    "field is static"
                );
                let reference = self.nonnull(frame.pop(stack)?)?;
                let slots = *self.instance_field_slots(reference, &key)?;
                frame.push_field(stack, &field.jtype, &slots)?;
                ExecOpResult::Continue
            }
            Op::PutField { index } => {
                let (key, field) = self.resolve_field(&cls.constant_pool, index)?;
                anyhow::ensure!(
                    field.access_flags & acc_field::STATIC == 0,
                    "field is static"
                );
                if field.access_flags & acc_field::FINAL != 0 {
                    anyhow::ensure!(
                        key.0 == cls.this_class && frame.method.name.as_str() == "<init>",
                        "final instance field can only be written in its declaring constructor"
                    );
                }
                let slots = frame.pop_field(stack, &field.jtype)?;
                let reference = self.nonnull(frame.pop(stack)?)?;
                *self.instance_field_slots(reference, &key)? = slots;
                ExecOpResult::Continue
            }
            Op::InvokeStatic { index }
            | Op::InvokeSpecial { index }
            | Op::InvokeVirtual { index }
            | Op::Invokeinterface { index, .. } => {
                return self.exec_invoke(thread, stack, frame, op, index);
            }
            Op::Return => ExecOpResult::Return(frame.return_value(stack, 0)?),
            Op::Ireturn | Op::Freturn | Op::Areturn => {
                ExecOpResult::Return(frame.return_value(stack, 1)?)
            }
            Op::Lreturn | Op::Dreturn => ExecOpResult::Return(frame.return_value(stack, 2)?),
            Op::Athrow => {
                let reference = self.nonnull(frame.pop(stack)?)?;
                let class = self.reference_class(reference)?;
                anyhow::ensure!(
                    self.is_subclass(Rc::clone(&class), "java/lang/Throwable")?,
                    "athrow expects a Throwable"
                );
                return Err(JavaException {
                    reference,
                    class: class.this_class.to_string(),
                }
                .into());
            }
            _ => anyhow::bail!("unimplemented instruction: {op:?}"),
        };

        Ok(res)
    }
}

impl JStackFrame {
    fn code(&self) -> anyhow::Result<&Code> {
        match &self.method.method_body {
            MethodBody::Java(code) => Ok(code),
            _ => anyhow::bail!("no Java code"),
        }
    }

    fn push_field(
        &mut self,
        stack: &mut [Slot],
        field_type: &JType,
        values: &[u32; 2],
    ) -> anyhow::Result<()> {
        for &value in &values[..field_type.slot_count()] {
            self.push_slot(stack, Slot::typed(value, field_type.is_reference()))?;
        }
        Ok(())
    }

    fn pop_field(&mut self, stack: &[Slot], field_type: &JType) -> anyhow::Result<[u32; 2]> {
        let mut slots = [0; 2];
        for slot in slots[..field_type.slot_count()].iter_mut().rev() {
            *slot = self.pop(stack)?;
        }
        slots[0] = field_type.narrow_slot(slots[0]);
        Ok(slots)
    }

    fn return_value(&mut self, stack: &[Slot], width: usize) -> anyhow::Result<JavaReturn> {
        anyhow::ensure!(
            self.method.return_slots() == width,
            "return opcode width does not match method"
        );
        Ok(match width {
            0 => JavaReturn::Void,
            1 => JavaReturn::One(self.pop(stack)?),
            2 => {
                let high = self.pop(stack)?;
                let low = self.pop(stack)?;
                JavaReturn::Two([low, high])
            }
            _ => unreachable!(),
        })
    }

    fn local(&self, index: u32) -> anyhow::Result<usize> {
        let MethodBody::Java(code) = &self.method.method_body else {
            anyhow::bail!("no Java code");
        };
        anyhow::ensure!(
            index < code.max_locals as u32,
            "invalid local variable index"
        );
        Ok((self.range.start + index) as usize)
    }

    fn push(&mut self, stack: &mut [Slot], value: u32) -> anyhow::Result<()> {
        self.push_slot(stack, Slot::Primitive(value))
    }

    fn push_slot(&mut self, stack: &mut [Slot], value: Slot) -> anyhow::Result<()> {
        let top = self.range.start + self.sp;
        anyhow::ensure!(top < self.range.end, "operand stack overflow");
        stack[top as usize] = value;
        self.sp += 1;
        Ok(())
    }

    fn pop(&mut self, stack: &[Slot]) -> anyhow::Result<u32> {
        Ok(self.pop_slot(stack)?.bits())
    }

    fn pop_slot(&mut self, stack: &[Slot]) -> anyhow::Result<Slot> {
        let value = self.peek(stack)?;
        self.sp -= 1;
        Ok(value)
    }

    fn push_wide(&mut self, stack: &mut [Slot], bits: u64) -> anyhow::Result<()> {
        for slot in wide_slots(bits) {
            self.push(stack, slot)?;
        }
        Ok(())
    }

    fn pop_wide(&mut self, stack: &[Slot]) -> anyhow::Result<u64> {
        let high = self.pop(stack)?;
        let low = self.pop(stack)?;
        Ok((u64::from(high) << 32) | u64::from(low))
    }

    fn peek(&self, stack: &[Slot]) -> anyhow::Result<Slot> {
        let MethodBody::Java(code) = &self.method.method_body else {
            anyhow::bail!("no Java code");
        };
        anyhow::ensure!(self.sp > code.max_locals as u32, "operand stack underflow");
        Ok(stack[(self.range.start + self.sp - 1) as usize])
    }

    fn branch(&mut self, pc: u32, offset: i32) -> anyhow::Result<()> {
        let target = i64::from(pc) + i64::from(offset);
        let MethodBody::Java(code) = &self.method.method_body else {
            anyhow::bail!("no Java code");
        };
        anyhow::ensure!(
            target >= 0 && target < code.code.len() as i64,
            "invalid branch target"
        );
        self.pc = target as u32;
        Ok(())
    }
}

impl JThreadContext {
    const MAX_STACK: usize = 1024;

    fn new(id: ThreadId) -> Self {
        Self {
            id,
            stack: Vec::new(),
            frames: Vec::new(),
            entry: None,
            entry_result: JavaReturn::Void,
            entry_result_is_reference: false,
            initializers: Vec::new(),
            deferred_threads: None,
        }
    }

    fn at_initializer_boundary(&self) -> bool {
        self.initializers
            .last()
            .is_some_and(|initializer| initializer.depth == self.frames.len())
    }

    fn accept_return(&mut self, value: JavaReturn, is_reference: bool) -> anyhow::Result<()> {
        if let Some(caller) = self.frames.last_mut() {
            for &slot in value.slots() {
                caller.push_slot(&mut self.stack, Slot::typed(slot, is_reference))?;
            }
        } else {
            self.entry_result = value;
            self.entry_result_is_reference = is_reference;
        }
        Ok(())
    }

    fn discard_frame(&mut self) {
        let frame = self.frames.pop().unwrap();
        self.stack.truncate(frame.range.start as usize);
    }

    fn new_frame(
        &mut self,
        class: Rc<JClass>,
        method: Rc<MethodInfo>,
    ) -> anyhow::Result<&mut JStackFrame> {
        let code = if let MethodBody::Java(code) = &method.method_body {
            code
        } else {
            anyhow::bail!("no code");
        };

        let max_locals = code.max_locals as u32;
        let max_stack = code.max_stack as u32;
        let size = max_locals + max_stack;
        let stack_consume = size as usize;
        let base = self.stack.len() as u32;
        anyhow::ensure!(
            self.stack.len() + stack_consume <= Self::MAX_STACK,
            "stack overflow"
        );
        let top = base + size;

        self.stack
            .resize(self.stack.len() + stack_consume, Slot::Primitive(0));
        self.frames.push(JStackFrame {
            range: std::ops::Range {
                start: base,
                end: top,
            },
            sp: max_locals,
            pc: 0,
            instruction_pc: 0,
            class,
            method,
        });

        Ok(self.frames.last_mut().unwrap())
    }
}

impl JClass {
    pub fn get_method(&self, name_desc: &str) -> anyhow::Result<Rc<MethodInfo>> {
        self.methods
            .get(name_desc)
            .with_context(|| format!("method {name_desc} not found"))
            .map(Rc::clone)
    }
}

impl MethodInfo {
    fn return_slots(&self) -> usize {
        self.ret_type.as_ref().map_or(0, JType::slot_count)
    }
}

#[cfg(test)]
mod runtime_tests;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn run_entry(vm: &mut JVM, id: ThreadId) -> anyhow::Result<JavaReturn> {
        loop {
            match vm.tick(|| Duration::ZERO, 1) {
                RunStatus::Ready => {}
                RunStatus::Finished(thread, result) if thread == id => return result,
                status => panic!("unexpected scheduler status: {status:?}"),
            }
        }
    }

    #[test]
    fn runs_original_masao_constructor_and_reads_fields() {
        assert_eq!(run_masao_startup(false, None).1, [70, 10]);
    }

    #[test]
    fn original_masao_start_reads_and_clamps_game_speed() {
        for (parameter, interval) in [
            (None, 70),
            (Some("bad"), 70),
            (Some("2147483648"), 70),
            (Some("+42"), 42),
            (Some("-5"), 1),
            (Some("1000"), 300),
        ] {
            assert_eq!(
                run_masao_startup(true, parameter).1,
                [interval, 10],
                "{parameter:?}"
            );
        }
    }

    #[test]
    fn original_masao_thread_sleeps_nine_times_before_init_j() {
        let (mut vm, fields) = run_masao_startup(true, Some("42"));
        assert_eq!(fields, [42, 10]);
        assert_eq!(vm.ready_threads.len(), 1);
        let entry = vm.ready_threads[0].entry.as_ref().unwrap();
        assert_eq!(entry.method.name_desc, "run()V");
        let applet = entry.args[0];
        let countdown = (
            Rc::new("MasaoConstruction".to_string()),
            "th_jmI".to_string(),
        );

        for step in 0..9 {
            let now = Duration::from_millis(step * 70);
            let deadline = now + Duration::from_millis(70);
            assert!(
                matches!(vm.tick(|| now, 100), RunStatus::WaitingUntil(until) if until == deadline)
            );
            assert_eq!(
                vm.instance_field_slots(applet, &countdown).unwrap()[0],
                9 - step as u32
            );

            assert!(matches!(
                vm.tick(|| deadline - Duration::from_millis(1), 100),
                RunStatus::WaitingUntil(until) if until == deadline
            ));
            assert_eq!(
                vm.instance_field_slots(applet, &countdown).unwrap()[0],
                9 - step as u32
            );
        }

        // Fifteen instructions from the last sleep to the call of init_j().
        assert!(matches!(
            vm.tick(|| Duration::from_millis(630), 15),
            RunStatus::Ready
        ));
        assert_eq!(vm.instance_field_slots(applet, &countdown).unwrap()[0], 0);
        let frame = vm.ready_threads[0].frames.last().unwrap();
        assert_eq!(frame.class.this_class.as_str(), "MasaoConstruction");
        assert_eq!(frame.method.name_desc, "init_j()V");
        assert_eq!(frame.pc, 0);
    }

    #[test]
    fn original_masao_runs_a_headless_title_loop_receives_input_and_initializes_stage() {
        use std::{
            cell::{Cell, RefCell},
            time::Duration,
        };

        struct TestAwt {
            title: Option<AwtObject>,
            title_drawn: bool,
            sprites: usize,
            repaints: Rc<Cell<usize>>,
            listeners: Rc<RefCell<Vec<(AwtListener, AwtObject)>>>,
        }

        impl AwtHost for TestAwt {
            fn component_size(&mut self, _: AwtObject) -> anyhow::Result<AwtSize> {
                Ok(AwtSize {
                    width: 512,
                    height: 320,
                })
            }

            fn document_base(&mut self, _: AwtObject) -> anyhow::Result<Option<String>> {
                Ok(Some("https://example.test/".to_owned()))
            }

            fn event(&mut self, event: AwtEvent<'_>) -> anyhow::Result<()> {
                match event {
                    AwtEvent::CreateImage {
                        image,
                        source:
                            AwtImageSource::File {
                                base,
                                filename: Some("title.gif"),
                            },
                    } => {
                        assert_eq!(base, Some("https://example.test/"));
                        self.title = Some(image);
                    }
                    AwtEvent::CreateImage {
                        source: AwtImageSource::Argb { size, pixels },
                        ..
                    } => {
                        assert_eq!(
                            size,
                            AwtSize {
                                width: 32,
                                height: 32
                            }
                        );
                        assert_eq!(pixels, &[0xff123456; 1024]);
                        self.sprites += 1;
                    }
                    AwtEvent::Repaint { .. } => {
                        assert!(
                            self.title_drawn,
                            "the title must be drawn before the first repaint"
                        );
                        assert!(self.sprites > 0, "sprite pixels must reach the host");
                        self.repaints.set(self.repaints.get() + 1);
                    }
                    AwtEvent::AddListener { kind, listener, .. } => {
                        self.listeners.borrow_mut().push((kind, listener));
                    }
                    _ => {}
                }
                Ok(())
            }

            fn draw_image(
                &mut self,
                _: AwtObject,
                image: Option<AwtObject>,
                x: i32,
                y: i32,
            ) -> anyhow::Result<bool> {
                assert_eq!((x, y), (0, 0));
                assert!(image.is_some());
                assert_eq!(image, self.title);
                self.title_drawn = true;
                Ok(true)
            }

            fn grab_pixels(
                &mut self,
                _: AwtObject,
                rect: AwtRect,
            ) -> anyhow::Result<Option<Vec<u32>>> {
                assert_eq!((rect.x, rect.y), (0, 0));
                assert_eq!(
                    rect.size,
                    AwtSize {
                        width: 320,
                        height: 800
                    }
                );
                Ok(Some(vec![0xff123456; rect.size.pixel_count()?]))
            }
        }

        let mut vm = JVM::new();
        stdlib::load_core(&mut vm);
        let repaints = Rc::new(Cell::new(0));
        let listeners = Rc::new(RefCell::new(Vec::new()));
        load_awt(
            &mut vm,
            TestAwt {
                title: None,
                title_drawn: false,
                sprites: 0,
                repaints: Rc::clone(&repaints),
                listeners: Rc::clone(&listeners),
            },
        )
        .unwrap();
        vm.set_applet_parameter("filename_title", "title.gif");
        for bytes in crate::res::MC_CLASS_FILES {
            vm.load_class(bytes).unwrap();
        }
        let (applet, constructor) = vm.construct("MasaoConstruction", "()V", &[]).unwrap();
        vm.retain_reference(applet).unwrap();
        assert_eq!(run_entry(&mut vm, constructor).unwrap(), JavaReturn::Void);
        for signature in ["init()V", "start()V"] {
            let callback = vm.invoke_instance(applet, signature, &[], true).unwrap();
            assert_eq!(run_entry(&mut vm, callback).unwrap(), JavaReturn::Void);
        }

        let mut now = Duration::ZERO;
        for _ in 0..4_096 {
            match vm.tick(|| now, 10_000) {
                RunStatus::Ready => {}
                RunStatus::WaitingUntil(deadline) => now = deadline,
                status => panic!("unexpected scheduler status: {status:?}"),
            }
            if repaints.get() == 3 {
                break;
            }
        }
        assert_eq!(repaints.get(), 3, "title loop did not repaint three times");

        let listeners = listeners.borrow();
        let listener_id = |kind| {
            listeners
                .iter()
                .find(|(registered, _)| *registered == kind)
                .unwrap()
                .1
                .id()
        };
        let read_field = |vm: &mut JVM, object, class: &str, field: &str| {
            vm.instance_field_slots(object, &(Rc::new(class.into()), field.into()))
                .unwrap()[0]
        };
        let keyboard = listener_id(AwtListener::Key);
        let mouse = listener_id(AwtListener::Mouse);
        for pressed in [true, false] {
            let callback = vm
                .queue_awt_key_event(keyboard, pressed, 90, u16::from(b'z'))
                .unwrap();
            assert_eq!(run_entry(&mut vm, callback).unwrap(), JavaReturn::Void);
            assert_eq!(
                read_field(&mut vm, keyboard, "GameKey", "tr1_fZ"),
                u32::from(pressed)
            );
            assert_eq!(read_field(&mut vm, keyboard, "GameKey", "key_codeI"), 90);
            assert_eq!(
                read_field(&mut vm, keyboard, "GameKey", "key_charC"),
                u32::from(b'z')
            );

            let callback = vm.queue_awt_mouse_event(mouse, pressed, 123, 45).unwrap();
            assert_eq!(run_entry(&mut vm, callback).unwrap(), JavaReturn::Void);
            assert_eq!(
                read_field(&mut vm, mouse, "GameMouse", "button_fZ"),
                u32::from(pressed)
            );
            assert_eq!(read_field(&mut vm, mouse, "GameMouse", "click_xI"), 123);
            assert_eq!(read_field(&mut vm, mouse, "GameMouse", "click_yI"), 45);
        }

        let main = read_field(&mut vm, applet, "MasaoConstruction", "mpLMainProgram;");
        let init = vm.invoke_instance(main, "init2()V", &[], true).unwrap();
        assert_eq!(run_entry(&mut vm, init).unwrap(), JavaReturn::Void);
        let flags = read_field(&mut vm, main, "MainProgram", "stage_1up_f[Z");
        let HeapObject::PrimitiveArray(_, slots) = vm.object(flags).unwrap() else {
            panic!("expected stage flags to be a primitive array");
        };
        assert_eq!(slots.as_slice(), &[1, 1, 1]);
    }

    fn run_masao_startup(start: bool, parameter: Option<&str>) -> (JVM, Vec<u32>) {
        use std::cell::RefCell;

        let mut vm = JVM::new();
        stdlib::load_core(&mut vm);
        if let Some(value) = parameter {
            vm.set_applet_parameter("game_speed", value);
        }
        for bytes in crate::res::MC_CLASS_FILES {
            vm.load_class(bytes).unwrap();
        }

        let masao = Rc::new("MasaoConstruction".to_string());
        let driver_name = Rc::new("ConstructorTest".to_string());
        let field_ref = |name: &str| ConstInfo::Fieldref {
            class: Rc::clone(&masao),
            name: Rc::new(name.into()),
            descriptor: Rc::new("I".into()),
        };
        let mut code = vec![
            0xbb, 0, 1,    // new MasaoConstruction
            0x59, // dup
            0xb7, 0, 2, // invokespecial MasaoConstruction.<init>
        ];
        if start {
            code.extend([
                0x59, 0x10, 99, 0xb5, 0,
                3, // set a sentinel to verify the exception handler writes 70
                0x59, 0xb6, 0, 6, // invokevirtual MasaoConstruction.start
            ]);
        }
        code.extend([
            0x59, // dup
            0xb4, 0, 3, // getfield th_interval
            0xb8, 0, 5, // invokestatic record
            0xb4, 0, 4, // getfield th_jm
            0xb8, 0, 5,    // invokestatic record
            0xb1, // return
        ]);
        let methods = [
            MethodInfo {
                access_flags: acc_method::STATIC,
                name: Rc::new("run".into()),
                name_desc: "run()V".into(),
                method_body: MethodBody::Java(Code {
                    max_stack: 3,
                    max_locals: 0,
                    code,
                    exception_table: vec![],
                }),
                ret_type: None,
                param_types: vec![],
            },
            MethodInfo {
                access_flags: acc_method::STATIC | acc_method::NATIVE,
                name: Rc::new("record".into()),
                name_desc: "record(I)V".into(),
                method_body: MethodBody::None,
                ret_type: None,
                param_types: vec![JType::scalar_of(JComponentType::Int)],
            },
        ]
        .into_iter()
        .map(|method| (method.name_desc.clone(), Rc::new(method)))
        .collect();
        let mut driver = parse::define_native_class(
            &driver_name,
            Some("java/lang/Object"),
            HashMap::new(),
            methods,
        );
        driver.constant_pool = ConstantPool {
            pool: vec![
                ConstInfo::None,
                ConstInfo::Class {
                    name: Rc::clone(&masao),
                },
                ConstInfo::Methodref {
                    class: Rc::clone(&masao),
                    name: Rc::new("<init>".into()),
                    descriptor: Rc::new("()V".into()),
                },
                field_ref("th_interval"),
                field_ref("th_jm"),
                ConstInfo::Methodref {
                    class: Rc::clone(&driver_name),
                    name: Rc::new("record".into()),
                    descriptor: Rc::new("(I)V".into()),
                },
                ConstInfo::Methodref {
                    class: Rc::clone(&masao),
                    name: Rc::new("start".into()),
                    descriptor: Rc::new("()V".into()),
                },
            ],
        };
        vm.load_native_class(driver);

        let values = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&values);
        vm.bind_native(&driver_name, "record(I)V", move |_, args| {
            captured.borrow_mut().push(args[0]);
            Ok(())
        });

        let class = vm.get_class(&driver_name).unwrap();
        let method = class.get_method("run()V").unwrap();
        let defer_spawned_threads = true;
        let id = vm
            .invoke_static(class, method, &[], defer_spawned_threads)
            .unwrap();
        run_entry(&mut vm, id).unwrap();
        let result = values.borrow().clone();
        (vm, result)
    }

    #[test]
    fn inherited_and_hidden_fields_have_separate_slots() {
        let mut vm = JVM::new();
        stdlib::load_core(&mut vm);
        let field = Rc::new(FieldInfo {
            access_flags: 0,
            name_desc: "valueI".into(),
            constant_value: None,
            jtype: JType::scalar_of(JComponentType::Int),
        });
        for (class, parent, declares_field) in [
            ("Parent", "java/lang/Object", true),
            ("Child", "Parent", false),
            ("Grandchild", "Child", true),
        ] {
            let mut fields = HashMap::new();
            if declares_field {
                fields.insert(field.name_desc.clone(), Rc::clone(&field));
            }
            vm.load_native_class(parse::define_native_class(
                class,
                Some(parent),
                fields,
                HashMap::new(),
            ));
        }
        let field_ref = |class: &str| ConstInfo::Fieldref {
            class: Rc::new(class.into()),
            name: Rc::new("value".into()),
            descriptor: Rc::new("I".into()),
        };
        let cp = ConstantPool {
            pool: vec![ConstInfo::None, field_ref("Child"), field_ref("Grandchild")],
        };
        let (inherited, _) = vm.resolve_field(&cp, 1).unwrap();
        let (hidden, _) = vm.resolve_field(&cp, 2).unwrap();
        assert_eq!(inherited.0.as_str(), "Parent");
        assert_eq!(hidden.0.as_str(), "Grandchild");

        let class = vm.get_class("Grandchild").unwrap();
        let first = vm.new_instance(Rc::clone(&class)).unwrap();
        let second = vm.new_instance(class).unwrap();
        assert_eq!(vm.instance_field_slots(first, &inherited).unwrap()[0], 0);
        vm.instance_field_slots(first, &inherited).unwrap()[0] = 42;
        assert_eq!(vm.instance_field_slots(first, &hidden).unwrap()[0], 0);
        assert_eq!(vm.instance_field_slots(second, &inherited).unwrap()[0], 0);
    }

    #[test]
    fn hello_runs_with_empty_and_multiple_arguments() {
        use std::cell::RefCell;
        for args in [vec![], vec!["first".to_string(), "日本語".to_string()]] {
            let mut vm = JVM::new();
            stdlib::load_core(&mut vm);
            vm.load_class(crate::res::SAMPLE_CLASS_FILES[0]).unwrap();
            let output = Rc::new(RefCell::new(Vec::new()));
            let captured = Rc::clone(&output);
            vm.bind_native("Hello", "println(Ljava/lang/String;)V", move |vm, args| {
                captured
                    .borrow_mut()
                    .push(vm.get_string(args[0])?.to_string());
                Ok(())
            });
            let reference = vm.string_array(&args).unwrap();
            let class = vm.get_class("Hello").unwrap();
            let method = class.get_method("main([Ljava/lang/String;)V").unwrap();
            let id = vm
                .invoke_static(class, method, &[reference], false)
                .unwrap();
            run_entry(&mut vm, id).unwrap();
            let mut expected = vec!["Hello, world!".to_string()];
            expected.extend(args);
            assert_eq!(*output.borrow(), expected);
        }
    }

    #[test]
    fn heap_references_are_shared_by_strings_and_arrays() {
        let mut vm = JVM::new();
        let array = vm.string_array(&[]).unwrap();
        let text = vm.intern_string(Rc::new("hello".into())).unwrap();
        assert_ne!(array, text);
        assert_eq!(vm.get_string(text).unwrap(), "hello");
        assert!(vm.get_string(array).is_err());
        assert!(vm.get_string(0).is_err());
        assert!(vm.get_string(u32::MAX).is_err());
        assert_eq!(vm.intern_string(Rc::new("hello".into())).unwrap(), text);
    }

    #[test]
    fn java_static_call_resumes_caller_and_reclaims_stack() {
        let mut vm = JVM::new();
        stdlib::load_core(&mut vm);
        vm.load_class(crate::res::SAMPLE_CLASS_FILES[0]).unwrap();
        let class = vm.classes.get_mut("Hello").unwrap();
        let class = Rc::get_mut(class).unwrap();
        // Replace the native println with a Java void method. Hello.main then
        // exercises Java frame creation, argument transfer and return to caller.
        let method = class
            .methods
            .get_mut("println(Ljava/lang/String;)V")
            .unwrap();
        let method = Rc::get_mut(method).unwrap();
        method.access_flags &= !acc_method::NATIVE;
        method.method_body = MethodBody::Java(Code {
            max_stack: 1,
            max_locals: 1,
            code: vec![0x2a, 0xbe, 0xb1], // aload_0; arraylength; return
            exception_table: vec![],
        });
        let main =
            Rc::get_mut(class.methods.get_mut("main([Ljava/lang/String;)V").unwrap()).unwrap();
        main.method_body = MethodBody::Java(Code {
            max_stack: 1,
            max_locals: 1,
            // Pass local 0 to println and resume here after its return.
            code: vec![0x2a, 0xb8, 0x00, 0x09, 0xb1],
            exception_table: vec![],
        });
        let array = vm.string_array(&[]).unwrap();
        let class = vm.get_class("Hello").unwrap();
        let method = class.get_method("main([Ljava/lang/String;)V").unwrap();
        let id = vm.invoke_static(class, method, &[array], false).unwrap();
        run_entry(&mut vm, id).unwrap();
        assert!(matches!(vm.tick(|| Duration::ZERO, 1), RunStatus::Idle));
    }

    fn frame(constants: Vec<ConstInfo>, max_stack: u16) -> (JThreadContext, JStackFrame) {
        let mut class = parse::define_native_class("Test", None, HashMap::new(), HashMap::new());
        class.constant_pool = ConstantPool { pool: constants };
        let method = Rc::new(MethodInfo {
            access_flags: acc_method::STATIC,
            name: Rc::new("test".into()),
            name_desc: "test()V".into(),
            method_body: MethodBody::Java(Code {
                max_stack,
                max_locals: 1,
                code: vec![],
                exception_table: vec![],
            }),
            ret_type: None,
            param_types: vec![],
        });
        let mut thread = JThreadContext::new(ThreadId(1));
        // Leave an older frame on the stack to test nonzero frame offsets.
        let class = Rc::new(class);
        thread
            .new_frame(Rc::clone(&class), Rc::clone(&method))
            .unwrap();
        thread.new_frame(class, method).unwrap();
        let frame = thread.frames.pop().unwrap();
        (thread, frame)
    }

    #[test]
    fn ldc_numeric_slots() {
        let mut vm = JVM::new();
        let (mut thread, mut frame) = frame(
            vec![
                ConstInfo::None,
                ConstInfo::Integer { bytes: -123 },
                ConstInfo::Float { bytes: -0.0 },
            ],
            2,
        );
        for index in [1, 2] {
            vm.exec_op(
                thread.id,
                &mut thread.stack,
                &mut frame,
                op::Op::Ldc { index },
            )
            .unwrap();
        }
        let base = frame.range.start as usize;
        assert_eq!(frame.sp, 3);
        assert!(
            thread.stack[..base + 1]
                .iter()
                .all(|slot| *slot == Slot::Primitive(0))
        );
        assert_eq!(thread.stack[base + 1].bits() as i32, -123);
        assert_eq!(thread.stack[base + 2], Slot::Primitive((-0.0f32).to_bits()));
        assert!(
            vm.exec_op(
                thread.id,
                &mut thread.stack,
                &mut frame,
                op::Op::Ldc { index: 1 }
            )
            .is_err()
        );
        assert_eq!(frame.sp, 3);
    }

    #[test]
    fn ldc_interns_strings_across_classes() {
        let mut vm = JVM::new();
        let mut references = Vec::new();
        for text in ["Hello, world!", "Hello, world!", "other"] {
            let text = Rc::new(text.to_owned());
            let (mut thread, mut frame) = frame(
                vec![
                    ConstInfo::None,
                    ConstInfo::String {
                        string: Rc::clone(&text),
                    },
                ],
                1,
            );
            vm.exec_op(
                thread.id,
                &mut thread.stack,
                &mut frame,
                op::Op::Ldc { index: 1 },
            )
            .unwrap();
            let Slot::Reference(reference) =
                thread.stack[(frame.range.start + frame.sp - 1) as usize]
            else {
                panic!("ldc string must produce a reference");
            };
            assert_ne!(reference, 0);
            assert_eq!(vm.strings.get(&text), Some(&reference));
            references.push(reference);
        }
        assert_eq!(references[0], references[1]);
        assert_ne!(references[0], references[2]);
    }

    #[test]
    fn ldc_rejects_invalid_constants() {
        let mut vm = JVM::new();
        let (mut thread, mut frame) = frame(vec![ConstInfo::None], 1);
        for index in [0, 1] {
            assert!(
                vm.exec_op(
                    thread.id,
                    &mut thread.stack,
                    &mut frame,
                    op::Op::Ldc { index }
                )
                .is_err()
            );
            assert_eq!(frame.sp, 1);
            assert!(thread.stack.iter().all(|slot| *slot == Slot::Primitive(0)));
        }
    }
}
