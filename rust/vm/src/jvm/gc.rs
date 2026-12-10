use super::*;

const COLLECTION_THRESHOLD: usize = 256 * 1024;

impl JVM {
    /// Keep an object alive while the host holds its ID across VM ticks.
    /// Each retain must be paired with a release. Null needs no retain.
    pub fn retain_reference(&mut self, reference: u32) -> anyhow::Result<()> {
        if reference != 0 {
            self.object(reference)?;
            *self.host_roots.entry(reference).or_default() += 1;
        }
        Ok(())
    }

    /// Drop one host root. Unreachable object IDs can be recycled on a later tick.
    pub fn release_reference(&mut self, reference: u32) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            self.host_roots.entry(reference)
        {
            if *entry.get() == 1 {
                entry.remove();
            } else {
                *entry.get_mut() -= 1;
            }
        }
    }

    pub(super) fn collect_if_needed(&mut self) {
        if self.allocated_since_gc >= COLLECTION_THRESHOLD {
            self.collect_garbage();
        }
    }

    pub(super) fn collect_garbage(&mut self) {
        let mut pending = Vec::new();
        pending.extend(self.host_roots.keys().copied());
        for runtime in self.class_rt.values() {
            trace_fields(runtime.static_fields.values(), &mut pending);
        }
        for thread in self
            .ready_threads
            .iter()
            .chain(self.sleeping_threads.iter().map(|(_, thread)| thread))
            .chain(self.class_waiters.values().flatten())
        {
            thread.trace(&mut pending);
        }

        // Only the scheduler calls this, between ticks, when there are no
        // temporary references on the Rust call stack.
        let mut marked = vec![false; self.heap.len()];
        {
            let awt = self.awt.as_ref().map(|state| state.borrow());
            while let Some(reference) = pending.pop() {
                let Some(index) = reference.checked_sub(1).map(|index| index as usize) else {
                    continue;
                };
                let Some(Some(object)) = self.heap.get(index) else {
                    continue;
                };
                if std::mem::replace(&mut marked[index], true) {
                    continue;
                }
                match object {
                    HeapObject::Instance(instance) => {
                        trace_fields(instance.fields.values(), &mut pending);
                        if let Some(awt) = &awt {
                            awt.trace(reference, &mut pending);
                        }
                    }
                    HeapObject::ReferenceArray(elements) => pending.extend(elements),
                    HeapObject::String(_) | HeapObject::PrimitiveArray(..) => {}
                }
            }
        }

        let is_live = |reference: u32| {
            reference != 0
                && marked
                    .get((reference - 1) as usize)
                    .copied()
                    .unwrap_or(false)
        };
        self.strings.retain(|_, reference| is_live(*reference));
        for (index, (object, &live)) in self.heap.iter_mut().zip(&marked).enumerate() {
            if !live && object.take().is_some() {
                self.free_objects.push(index as u32 + 1);
            }
        }
        if let Some(awt) = &self.awt {
            awt.borrow_mut().sweep(is_live);
        }
        self.allocated_since_gc = 0;
    }
}

fn trace_fields<'a>(fields: impl Iterator<Item = &'a FieldSlots>, pending: &mut Vec<u32>) {
    pending.extend(
        fields
            .filter(|field| field.is_reference)
            .map(|field| field.values[0]),
    );
}

impl JThreadContext {
    fn trace(&self, pending: &mut Vec<u32>) {
        for frame in &self.frames {
            let active =
                &self.stack[frame.range.start as usize..(frame.range.start + frame.sp) as usize];
            pending.extend(active.iter().filter_map(|slot| match slot {
                Slot::Reference(reference) => Some(*reference),
                Slot::Primitive(_) => None,
            }));
        }
        if let Some(entry) = &self.entry {
            pending.extend(
                entry
                    .args
                    .iter()
                    .zip(entry.method.argument_references())
                    .filter_map(|(&bits, is_reference)| is_reference.then_some(bits)),
            );
        }
        if self.entry_result_is_reference {
            pending.extend(self.entry_result.slots());
        }
        for thread in self.deferred_threads.iter().flatten() {
            thread.trace(pending);
        }
    }
}

impl MethodInfo {
    pub(super) fn argument_references(&self) -> impl Iterator<Item = bool> + '_ {
        (self.access_flags & acc_method::STATIC == 0)
            .then_some(true)
            .into_iter()
            .chain(
                self.param_types.iter().flat_map(|param| {
                    std::iter::repeat_n(param.is_reference(), param.slot_count())
                }),
            )
    }

    pub(super) fn returns_reference(&self) -> bool {
        self.ret_type.as_ref().is_some_and(JType::is_reference)
    }
}

impl HeapObject {
    /// Estimate allocation pressure from object storage and owned payloads.
    pub(super) fn allocation_size(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::String(text) => size_of::<String>() + text.capacity(),
                Self::ReferenceArray(elements) | Self::PrimitiveArray(_, elements) => {
                    elements.capacity() * size_of::<u32>()
                }
                Self::Instance(instance) => {
                    instance.fields.capacity() * size_of::<(InstanceFieldKey, FieldSlots)>()
                        + instance
                            .fields
                            .keys()
                            .map(|(_, key)| key.capacity())
                            .sum::<usize>()
                }
            }
    }
}
