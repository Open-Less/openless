import argparse,json,math,struct

def load(path):
 with open(path,'rb') as f:
  assert f.read(5)==b'OLLM1'; order,_,n=struct.unpack('<BBI',f.read(6)); m={}
  for _ in range(n):
   hl=struct.unpack('<B',f.read(1))[0]; h=f.read(hl).decode(); cl=struct.unpack('<B',f.read(1))[0]; c=f.read(cl).decode(); s=struct.unpack('<f',f.read(4))[0]; m.setdefault(h,[]).append((s,c))
 return order,m

def evaluate(model, rows):
 order,m=model; total=top1=top5=top10=mrr=0.0
 for text in rows:
  text=''.join(x for x in text if not x.isspace())
  if len(text)<order: continue
  for i in range(order-1,len(text)):
   h=text[i-order+1:i]; gold=text[i]; pred=sorted(m.get(h,[]),reverse=True)
   if not pred: continue
   total+=1; vals=[c for _,c in pred]; rank=vals.index(gold)+1 if gold in vals else 0
   top1 += rank==1; top5 += 0<rank<=5; top10 += 0<rank<=10; mrr += 1/rank if rank else 0
 return {'examples':int(total),'top1':top1/total if total else 0,'top5':top5/total if total else 0,'top10':top10/total if total else 0,'mrr':mrr/total if total else 0}

a=argparse.ArgumentParser(); a.add_argument('corpus'); a.add_argument('old'); a.add_argument('new'); a.add_argument('out'); x=a.parse_args()
rows=[json.loads(l)['text'] for l in open(x.corpus,encoding='utf8') if l.strip()]
res={'corpus':x.corpus,'old':evaluate(load(x.old),rows),'new':evaluate(load(x.new),rows)}
res['delta']={k:res['new'][k]-res['old'][k] for k in ('top1','top5','top10','mrr')}
json.dump(res,open(x.out,'w',encoding='utf8'),ensure_ascii=False,indent=2); print(json.dumps(res,ensure_ascii=False,indent=2))
