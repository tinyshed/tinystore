p='AGENTS.md'
s=open(p,encoding='utf-8').read()
def rep(old,new):
    global s
    if s.count(old)!=1:
        raise SystemExit(f"expected one of {old[:60]!r}: {s.count(old)}")
    s=s.replace(old,new)
rep("a backup's zip in pieces within the client's credit, for an admin ", "a backup's zip in pieces within the client's credit, for an admin; a lock's hold answered once its key is given, and its lease renewed and let go by its id ")
rep("a store's logger following the config `log`, and a store's backup, over protocol 2", "a store's logger following the config `log`, a store's backup, and locks and semaphores whose leases the SDK renews, over protocol 2")
open(p,'w',encoding='utf-8',newline='\n').write(s)
print('ok')
