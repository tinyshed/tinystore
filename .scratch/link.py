import sys,re
eng=sys.argv[1]; pairs=dict(a.split('=',1) for a in sys.argv[2:])
p='docs/README.md'; s=open(p,encoding='utf8').read()
start=s.index(f'](guides/{eng}/README.md)'); end=min(i for i in (s.find('\n### ',start), s.find('\n## ',start)) if i!=-1)
sec=s[start:end]
for k,v in pairs.items():
    line='\n- '+k+'\n'
    assert sec.count(line)==1,(k,sec.count(line))
    sec=sec.replace(line,'\n- ['+k+'](guides/'+eng+'/'+v+')\n')
s=s[:start]+sec+s[end:]
open(p,'w',encoding='utf8').write(s)
p=f'docs/guides/{eng}/README.md'; s=open(p,encoding='utf8').read()
for k,v in pairs.items():
    old='| '+k+' '
    if s.count(old)!=1: print('overview row missing:',k); continue
    s=s.replace(old,'| ['+k+']('+v+') ')
open(p,'w',encoding='utf8').write(s)
