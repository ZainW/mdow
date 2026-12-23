"""Finds `if PLACE is .Pat(x) { … }` and `let .Pat(x) = PLACE else` bodies that change x: a copy.
PLACE must be a path with a field, not a call or `move`."""
import re,sys
from pathlib import Path
MUT=r'(?:push|push_str|push_byte|clear|pop|insert|remove|truncate|replace_text|set_selection|apply|retain|sort|sort_by|extend|append|set|take|put|move_on|scroll_\w+|query_changed|poll|key|update|select|toggle|next|previous|step|cancel|close|start|stop|reset|fill|drain|begin|end)'
def body(s,i):
    d=0
    for j in range(i,len(s)):
        if s[j]=='{': d+=1
        elif s[j]=='}':
            d-=1
            if d==0: return s[i:j]
    return s[i:]
for f in sorted(p for d in sys.argv[1:] for p in Path(d).rglob('*.blood')):
    s=f.read_text()
    for m in re.finditer(r'(?:if|while|&&) ((?:[a-z_]\w*)(?:\.\w+|\[[^\]]*\])*) is \.\w+\((\w+)\)',s):
        b=s.find('{',m.end())
        if b<0: continue
        x=m.group(2); t=body(s,b)
        hits=re.findall(rf'(?<![\w.]){x}(?:\.\w+|\[[^\]]*\])* ?(?:[-+*/|&^]?=)(?!=)[^\n]*',t)+re.findall(rf'(?<![\w.]){x}(?:\.\w+|\[[^\]]*\])*\.{MUT}\([^\n]*',t)+re.findall(rf'mut {x}\b[^\n]*',t)
        if hits: print(f"{f}:{s.count(chr(10),0,m.start())+1}: {m.group(0)}  ->  {hits[0][:90]}")
