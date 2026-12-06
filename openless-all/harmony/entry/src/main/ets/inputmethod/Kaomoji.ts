// Curated text faces, deliberately independent of Unicode Emoji suggestions.
export class KaomojiCategory {
  name: string;
  values: string[];
  constructor(name:string,values:string[]) { this.name=name;this.values=values; }
}
export const KAOMOJI: KaomojiCategory[] = [
  new KaomojiCategory('开心',['(＾▽＾)','(*^▽^*)','(≧▽≦)','ヽ(・∀・)ﾉ','(⌒‿⌒)','(✧∀✧)','(*≧ω≦*)','(o´▽`o)']),
  new KaomojiCategory('卖萌',['(｡･ω･｡)','(=^･ω･^=)','(๑•̀ㅂ•́)و✧','(づ｡◕‿‿◕｡)づ','(⁄ ⁄•⁄ω⁄•⁄ ⁄)','(・ω<)','(◕‿◕)','ʕ•ᴥ•ʔ']),
  new KaomojiCategory('无奈',['╮(￣▽￣)╭','┐(￣ヘ￣)┌','(；一_一)','(￣ω￣;)','(눈_눈)','(¬_¬)','(；￣Д￣)','(ー_ー)']),
  new KaomojiCategory('惊讶',['Σ(°ロ°)','(⊙_⊙)','Σ(ﾟДﾟ)','(°ロ°) !','(O_O;)','(・_・ヾ','(ﾟοﾟ人))','(⊙ω⊙)']),
  new KaomojiCategory('庆祝',['ヽ(*・ω・)ﾉ','٩(◕‿◕｡)۶','(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧','☆*:.｡.o(≧▽≦)o.｡.:*☆','＼(＾▽＾)／','(ﾉ´ヮ`)ﾉ*: ･ﾟ','(*・ω・)ﾉ','(＾▽＾)っ♪'])
];
export function kaomojiValues(category:string,recent:string[]):string[] {
  const known:string[]=[];KAOMOJI.forEach((group:KaomojiCategory)=>known.push(...group.values));
  return category==='最近'?recent.filter((value:string,index:number,rows:string[])=>known.includes(value)&&rows.indexOf(value)===index).slice(0,24):(KAOMOJI.find((group:KaomojiCategory)=>group.name===category)?.values||[]);
}
