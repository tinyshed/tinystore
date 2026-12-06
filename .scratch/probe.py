import sys
p='crates/tinystore/src/metrics/snapshot.rs'; s=open(p,encoding='utf-8').read()
if sys.argv[1]=='on':
    s=s.replace('''const KEPT_CLOCKS: usize = 64;''','''const KEPT_CLOCKS: usize = 64;
pub static PROBE: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];
fn probe<T>(slot: usize, work: impl FnOnce() -> T) -> T { let t = std::time::Instant::now(); let out = work(); PROBE[slot].fetch_add(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed); out }''')
    s=s.replace('''        let state = self.state(id, window, now, self.budget.bytes_left() as i64)?;''','''        let room = self.budget.bytes_left() as i64;
        let state = probe(0, || self.state(id, window, now, room))?;''')
    s=s.replace('''        let rows = self.group_rows(if before { GROUPS_AND_BEFORE } else { GROUPS }, id, window)?;
        let mut parts = Vec::new();
        let mut carried = None;
        for row in rows {
            let clock = self.clock(row.clock)?;
            let group = Group::decode(self.zstd, &row, clock)?;''','''        let rows = probe(1, || self.group_rows(if before { GROUPS_AND_BEFORE } else { GROUPS }, id, window))?;
        let mut parts = Vec::new();
        let mut carried = None;
        for row in rows {
            let clock = probe(2, || self.clock(row.clock))?;
            let zstd = &mut *self.zstd;
            let group = probe(3, || Group::decode(zstd, &row, clock))?;''')
    s=s.replace('''                    block.body = self.payload(block.payload, block.body_len)?;''','''                    let (id, len) = (block.payload, block.body_len);
                    block.body = probe(4, || self.payload(id, len))?;''')
    s=s.replace('''        let found = matching::find(reading.connection, asked, reading.budget)?;''','''        let found = probe(5, || matching::find(reading.connection, asked, reading.budget))?;''')
    open(p,'w',encoding='utf-8',newline='\n').write(s)
