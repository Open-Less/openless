// Original OpenLess vector artwork, following renderNav2HeroVisual / real-kb-shell
// in docs/design/mobile-ui-wireframe.html. No fonts, raster images or system glyphs.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../entry/src/main/resources');
const check = process.argv.includes('--check');
// Monoline key legends in a 6 x 8 grid, kept as geometry for SDK SVG portability.
const letters = {
 Q:'M1 1H5V7H1ZM3 5L6 8', W:'M0 0L1 8L3 4L5 8L6 0', E:'M6 0H0V8H6M0 4H5', R:'M0 8V0H5V4H0M3 4L6 8', T:'M0 0H6M3 0V8', Y:'M0 0L3 4L6 0M3 4V8', U:'M0 0V7L1 8H5L6 7V0', I:'M1 0H5M3 0V8M1 8H5', O:'M1 0H5L6 1V7L5 8H1L0 7V1Z', P:'M0 8V0H5L6 1V3L5 4H0',
 A:'M0 8L3 0L6 8M1 5H5', S:'M6 0H1L0 1V3L1 4H5L6 5V7L5 8H0', D:'M0 0H3L6 2V6L3 8H0Z', F:'M0 8V0H6M0 4H5', G:'M6 1L5 0H1L0 1V7L1 8H6V4H3', H:'M0 0V8M6 0V8M0 4H6', J:'M6 0V7L5 8H1L0 7V5', K:'M0 0V8M6 0L0 4L6 8', L:'M0 0V8H6', Z:'M0 0H6L0 8H6', X:'M0 0L6 8M6 0L0 8', C:'M6 1L5 0H1L0 1V7L1 8H5L6 7', V:'M0 0L3 8L6 0', B:'M0 0H4L6 2L4 4H0M4 4L6 6L4 8H0V0', N:'M0 8V0L6 8V0', M:'M0 8V0L3 4L6 0V8'
};
for (const mode of ['base', 'dark']) {
 const dark = mode === 'dark';
 const ink = dark ? '#e5edf8' : '#26364c', muted = dark ? '#9aaac1' : '#6e829c';
 const surface = dark ? '#27364b' : '#ffffff', shell = dark ? '#1a273a' : '#e9eff7';
 const accent = dark ? '#77b4ff' : '#3478f6', teal = dark ? '#54d2ce' : '#30b0c7';
 const rect = (x,y,w,h,r,fill,extra='') => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${fill}" ${extra}/>`;
 const line = (d,color=ink,width=1.5) => `<path d="${d}" fill="none" stroke="${color}" stroke-width="${width}" stroke-linecap="round" stroke-linejoin="round"/>`;
 const word = (value,x,y,color=ink,scale=0.8) => `<g transform="translate(${x} ${y}) scale(${scale})">` + [...value].map((letter,i) => letter === ' ' ? '' : `<g transform="translate(${i*9} 0)">${line(letters[letter],color,1.1)}</g>`).join('') + '</g>';
 const mic = (x,y) => `<g transform="translate(${x} ${y})">${rect(-3,-7,6,11,3,'none',`stroke="${accent}" stroke-width="1.8"`)}${line('M-6 0V1A6 6 0 0 0 6 1V0M0 7V10M-3 10H3',accent)}</g>`;
 const sparkle = (x,y) => line(`M${x} ${y-5}L${x+2} ${y-1}L${x+6} ${y+1}L${x+2} ${y+3}L${x} ${y+7}L${x-2} ${y+3}L${x-6} ${y+1}L${x-2} ${y-1}Z`,accent);
 const frame = rect(25,26,270,166,21,dark?'#101b2b':'#d5e1f2') + rect(25,22,270,166,21,shell,`stroke="${dark?'#43516a':'#d0dcec'}"`);
 let keyboard = frame + rect(36,32,116,24,12,surface) + sparkle(49,43) + word('STYLE',65,40,ink,0.9) + line('M136 42L139 45L142 42',muted) + rect(243,29,40,28,14,'none',`stroke="${accent}" stroke-width="2"`) + rect(247,33,32,20,10,surface) + mic(263,42);
 for (const [row,keys] of ['QWERTYUIOP','ASDFGHJKL','ZXCVBNM'].entries()) {
   const start = row===0?35:row===1?48:74;
   [...keys].forEach((letter,i) => {
     const x=start+i*25, y=65+row*28;
     keyboard += `<g data-key="${letter}">${rect(x,y+1,22,24,5,dark?'#0e1928':'#c6d2e2')}${rect(x,y,22,23,5,surface)}<g transform="translate(${x+8} ${y+7})">${line(letters[letter],ink,1.1)}</g></g>`;
   });
 }
 keyboard += rect(35,121,34,23,5,surface) + line('M45 135V130H41L52 124L63 130H59V135Z',muted) + rect(253,121,32,23,5,surface) + line('M261 128H276V138H261L257 133ZM265 130L271 136M271 130L265 136',muted);
 keyboard += rect(35,150,37,25,6,surface) + line('M45 158V167M51 158H55V162H51V167H55M60 158H65V167H60M61 162H65',muted,1) + rect(77,150,27,25,6,surface) + `<circle cx="90" cy="162" r="7" fill="none" stroke="${muted}"/>` + line('M83 162H97M90 155C85 158 85 166 90 169M90 155C95 158 95 166 90 169',muted,1) + rect(109,150,116,25,6,surface) + line('M153 165H182',muted) + rect(230,150,55,25,6,accent) + line('M267 157V163H248M252 159L248 163L252 167',dark?'#13243d':'#ffffff');
 const toolbar = frame + rect(36,33,248,29,10,surface) + sparkle(50,46) + word('OPENLESS',65,43,ink,0.8) + rect(208,39,65,17,8,dark?'#324e79':'#deebff') + word('SMART',219,44,accent,0.8);
 const style = toolbar + word('UH TOMORROW AT THREE',45,80,muted,0.85) + line('M42 83H195',muted,1) + word('DESIGN REVIEW',45,106,ink,1.2) + word('TOMORROW AT THREE',45,123,ink,0.95) + rect(40,148,108,24,8,dark?'#324e79':'#e0ecff') + word('TRANSLATE',50,157,accent,0.95) + rect(157,148,120,24,8,dark?'#24494d':'#dff4f4') + word('MEETING NOTES',168,157,teal,0.85);
 const sync = toolbar + rect(41,77,104,25,8,surface) + word('OPENLESS',51,86,accent,1) + rect(153,77,125,25,8,surface) + word('SENSEVOICE',164,86,teal,1) + rect(41,110,123,25,8,surface) + word('SWIFTUI',52,119,ink,1) + rect(173,110,105,25,8,surface) + word('HARMONY',184,119,ink,1) + word('ENCRYPTED SYNC',46,154,muted,1) + `<circle cx="256" cy="157" r="15" fill="${dark?'#214a3b':'#d9f3e2'}"/>` + line('M249 155V150A7 7 0 0 1 263 150V155',teal,2) + rect(248,154,16,12,3,teal) + line('M256 158V162',surface,2);
 for (const [i,art] of [keyboard,style,sync].entries()) {
   const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 210" fill="none">${art}</svg>\n`;
   const target = path.join(root,mode,'media',`home_hero_${i}.svg`);
   if(check) { if(fs.readFileSync(target,'utf8')!==svg) throw new Error(`Stale artwork: ${target}`); }
   else { fs.mkdirSync(path.dirname(target),{recursive:true}); fs.writeFileSync(target,svg); }
 }
}
console.log('Home vector illustrations verified (3 slides × light/dark)');
