p='crates/tinystore/src/wire/locks.rs'
s=open(p,encoding='utf-8').read()
old="""/// The holds of a connection not yet answered, by stream, each with its
/// place in line once it waits.
#[derive(Default)]
pub(crate) struct Holds {
    asking: Mutex<HashMap<u32, Option<(u64, Weak<Locks>)>>>,
}"""
new="""/// The holds of a connection not yet answered, by stream, each with its
/// place in line once it waits.
#[derive(Default)]
pub(crate) struct Holds {
    asking: Mutex<HashMap<u32, Option<InLine>>>,
}

/// A hold's waiter in the line of the store's locks it waits in.
type InLine = (u64, Weak<Locks>);"""
assert s.count(old)==1
s=s.replace(old,new)
open(p,'w',encoding='utf-8',newline='\n').write(s)
print('ok')
