import argparse,json,collections,math,struct
p=argparse.ArgumentParser(); p.add_argument('corpus'); p.add_argument('out'); p.add_argument('--order',type=int,default=6); p.add_argument('--limit',type=int,default=200000); a=p.parse_args()
counts=collections.Counter(); totals=collections.Counter(); n=0
for line in open(a.corpus,encoding='utf8'):
 try:t=json.loads(line)['text']
 except:continue
 t='^'*(a.order-1)+t+'$'; n+=1
 for i in range(a.order-1,len(t)):
  h=t[i-a.order+1:i]; c=t[i]; counts[(h,c)]+=1; totals[h]+=1
  if sum(counts.values())>=a.limit: break
 if sum(counts.values())>=a.limit: break
with open(a.out,'wb') as f:
 f.write(b'OLLM1'); f.write(struct.pack('<BBI',a.order,0,len(counts)))
 for (h,c),v in counts.items():
  hb=h.encode(); cb=c.encode(); f.write(struct.pack('<B',len(hb))); f.write(hb); f.write(struct.pack('<B',len(cb))); f.write(cb); f.write(struct.pack('<f',math.log(v/totals[h])))
print('rows',len(counts),'docs',n,'out',a.out)
