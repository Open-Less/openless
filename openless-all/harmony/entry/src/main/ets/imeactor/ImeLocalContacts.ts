// Source group is local-only and never part of provider/ASR configuration.
export interface ContactNameGroup { source:string; generation:string; names:string[]; }
export function normalizeContactNames(names:string[]):string[]{
  const result:string[]=[];
  for(const value of names.slice(0,2048)){
    if(typeof value!=='string')continue;
    const name=value.trim();
    if(!name||name.length>128||Array.from(name).length>64||Array.from(name).some((c:string)=>c.length===1&&c.charCodeAt(0)>=0xD800&&c.charCodeAt(0)<=0xDFFF)||/[\u0000-\u001f\u007f-\u009f]/.test(name)||result.includes(name))continue;
    result.push(name);if(result.length===256)break;
  }
  return result;
}
export function contactCompletions(raw:string,decoded:string[],names:string[]):string[]{
  if(!raw)return decoded.slice(0,16);
  const base=decoded.slice(0,8);const prefixes=base.concat([raw]).filter((s:string)=>s.length>0);
  const extra=names.filter((name:string)=>prefixes.some((prefix:string)=>name.toLowerCase().startsWith(prefix.toLowerCase())&&name!==prefix)).slice(0,8);
  return Array.from(new Set<string>((extra.length?decoded.slice(0,8):decoded.slice(0,16)).concat(extra))).slice(0,16);
}
