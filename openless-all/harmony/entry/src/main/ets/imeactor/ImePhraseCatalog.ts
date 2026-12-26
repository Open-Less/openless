import { LiveSnippet } from './ImeLiveController';

/** Local configuration only. Does not read a clipboard or authorize editor writes. */
export class ImePhraseCatalog {
  static valid(row:LiveSnippet):boolean {
    return !!row && typeof row.trigger==='string' && typeof row.template==='string' &&
      (row.category===undefined||typeof row.category==='string') && (row.pinned===undefined||typeof row.pinned==='boolean') &&
      /^[a-z0-9_]{1,24}$/.test(row.trigger) && !!row.template &&
      Array.from(row.template).length<=512 && !/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(row.template) &&
      !/[{}]/.test(row.template.replace(/\{date\}/g,'').replace(/\{time\}/g,'')) &&
      Array.from(row.category||'').length<=32 && !/[\x00-\x1f\x7f-\x9f]/.test(row.category||'');
  }
  static validate(rows:LiveSnippet[]):boolean {
    if(rows.length>64)return false;
    const seen:string[]=[];
    for(const row of rows){if(!this.valid(row)||seen.includes(row.trigger))return false;seen.push(row.trigger);}
    return true;
  }
  static expand(template: string, now: Date = new Date()): string {
    const day = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
    const time = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
    return template.replace(/\{date\}/g, day).replace(/\{time\}/g, time);
  }
  static filter(rows:LiveSnippet[],query:string,category:string=''):LiveSnippet[] {
    const q=query.toLowerCase();
    return rows.filter((row:LiveSnippet)=>(!category||row.category===category)&&
      (!q||[row.trigger,row.template,row.category||''].some((part:string)=>part.toLowerCase().includes(q))))
      .sort((a:LiveSnippet,b:LiveSnippet)=>Number(b.pinned===true)-Number(a.pinned===true));
  }
}
