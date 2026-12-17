from pathlib import Path
import onnx,numpy as np,sys
from onnx import numpy_helper as nh,helper
from onnxruntime.quantization.matmul_nbits_quantizer import MatMulNBitsQuantizer
# Usage: python quantize.py INPUT_COMPACT_ONNX OUTPUT_ONNX
m=onnx.load(Path(sys.argv[1]));g=m.graph
init={t.name:nh.to_array(t) for t in g.initializer};prod={o:n for n in g.node for o in n.output};cons={}
for n in g.node:
 for i in n.input:cons.setdefault(i,[]).append(n)
remove=set();new=[]
for n in list(g.node):
 if n.op_type!='MatMulInteger':continue
 dq=prod[n.input[0]];cast=cons[n.output[0]][0];mul=cons[cast.output[0]][0]
 sm=prod[mul.input[1] if mul.input[0]==cast.output[0] else mul.input[0]]
 scale=next(init[i] for i in sm.input if i in init)
 w=(init[n.input[1]].astype(np.float32)-init[n.input[3]].astype(np.float32))*scale
 wn=n.name+'_restored';g.initializer.append(nh.from_array(w,wn))
 new.append(helper.make_node('MatMul',[dq.input[0],wn],list(mul.output),name=n.name+'_float'))
 remove.update([n.name,cast.name,mul.name,sm.name])
# Restore projection, too.
for n in list(g.node):
 if n.op_type=='DequantizeLinear':
  w=init[n.input[0]].astype(np.float32)*init[n.input[1]]
  g.initializer.append(nh.from_array(w,n.output[0]));remove.add(n.name)
keep=[n for n in g.node if n.name not in remove and n.op_type!='DynamicQuantizeLinear']
# Topological sorting including outer-scope references in subgraphs is left to ORT.
keep+=new
available={t.name for t in g.initializer}|{i.name for i in g.input};ordered=[]
while keep:
 ready=[n for n in keep if all(not i or i in available for i in n.input)]
 if not ready:raise RuntimeError('sort stalled')
 for n in ready:ordered.append(n);available.update(n.output);keep.remove(n)
del g.node[:];g.node.extend(ordered)
def prune(g):
 used={i for n in g.node for i in n.input}
 for n in g.node:
  for a in n.attribute:
   if a.type==onnx.AttributeProto.GRAPH:
    used.update(i for sn in a.g.node for i in sn.input)
 kept=[t for t in g.initializer if t.name in used];del g.initializer[:];g.initializer.extend(kept)
prune(g)
q=MatMulNBitsQuantizer(m,block_size=64,is_symmetric=True,accuracy_level=4)
q.process();out=Path(sys.argv[2]);q.model.save_model_to_file(str(out),use_external_data_format=False)
print(out,out.stat().st_size)
