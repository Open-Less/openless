// English word prediction for the letter keyboard. Frequency-ordered common
// words; prefix completion first, then single-edit neighbours for typos.
// Pure and synchronous: typed letters are already committed to the editor by
// InputSession, so predictions never block typing.

const WORDS: string[] = [
  'the be of and a to in he have it that was for on are as with his they i at be this have from or one had by words but not what all were we when your can said there use an each which she do how their if will up other about out many then them these so some her would make like him into time has look two more write go see number no way could people my than first water been call who oil its now find long down day did get come made may part over new sound take only little work know place year live me back give most very after thing our just name good sentence man think say great where help through much before line right too mean old any same tell boy follow came want show also around form three small set put end does another large must big even such because turn here why ask went men read need land different home us move try kind hand picture again change off play spell air away animal house point page letter mother answer found study still learn should world high every near add food between own below country plant last school father keep tree never start city earth eye light thought head under story saw left few while along might close something seem next hard open example begin life always those both paper together got group often run ',
  'important children side feet car mile night walk white sea began grow took river four carry state once book hear stop without second later miss idea enough eat face watch far indian really almost let above girl sometimes mountain cut young talk soon list song being leave family it body music color stand sun question fish area mark dog horse birds problem complete room knew since ever piece told usually friends easy heard order red door sure become top ship across today during short better best however low hours black products happened whole measure remember early reached listen wind rock space covered fast several hold toward step morning passed vowel true hundred against pattern numeral table north slowly money map busy pulled draw voice seen cold cried plan notice south sing war ground fall king town unit figure certain field travel wood fire upon done english road half ten fly gave box finally wait correct oh quickly person became produce fact street inch multiply nothing course stay wheel full force blue object decide surface deep moon island foot system busy test record boat common gold possible plane stead dry wonder laugh thousand ago ran check game shape equate hot miss brought heat snow tire bring yes distant fill east paint language among unit power town fine certain flew floor wonder lie box clearly inch nothing wand ',
  'hello thanks thank please sorry welcome today tomorrow yesterday morning afternoon evening night friend friends family people time day week month year love like want know think go going come coming say said tell look looking see get got make made  take good great fine nice well happy glad sure right now later soon maybe really very much many more most little some any every all no not only also just still already always never often sometimes usually here there where when why how what who whom whose which this that these those am is are was were be been being have has had do does did will would shall should can could may might must need dare ought used let lets get gets got make makes take takes see sees saw know knows knew think thinks thought feel feels felt want wants wanted look looks looked use uses used find finds found give gives gave tell tells told work works worked call calls called try tries tried ask asks asked need needs needed feel part child eye woman life hand door place week case point government company system program question night point work government number night point follow country large family united states car called example sometimes develop machine limited problem american model foot green discussion water fact today congress star themselves serious ground talk particularly cameras page fear situation foreign security evening everyone bowl illegal suffer election per bloom spend heap wish justify outer empty secretary doubt respond accurate pull immediate calm whistle collar neat severe stick ought accuse  matched clerk nail maze lease crop jungle doll saddle moral bias rip pursue grave knife match peel climb breeze useless cruel flag monkey tray bone cancel sticky boil nylon hell gossip bend nest politics juice quote rough audit sigh bedroom middle liquid clothing desperate hiding rod convention symptom lick nephew audience obscure skip opinion peaceful guideline pepper loop soldier warn audience embrace explosion depth smoke painting swallow publish promote fountain headache grape extraordinary aboard unfold bullet slime barn keyboard weed unpack trail summit chariot infer tomato oppress album tumble toothpaste lagoon twig poverty dump marble spike violin swing stem muddy pocket rhyme rubbish turtle shelf furnace saddle underwear veer treaty trumpet upset branch slam guilt supreme riot leader revolt crown tactic freeze wrap herd diary antique random trim edition bowl mistress chorus crystal giant swallow terrible thunder dinner suit terrible useless gospel wallet',
  'cat cats dog dogs bird birds fish fishes horse horses cow cows pig pigs sheep goat goats chicken chickens duck ducks mouse mice rabbit rabbits bear bears lion lions tiger tigers elephant elephants monkey monkeys snake snakes frog frogs spider spiders butterfly butterflies bee bees ant ants tree trees flower flowers grass leaves leaf water river rivers lake lakes sea seas ocean oceans mountain mountains hill hills valley valleys forest forests rain snow sun moon star stars sky clouds cloud wind winds fire fires earth ground stone stones rock rocks sand beach beaches island islands house houses home homes room rooms door doors window windows table tables chair chairs bed beds book books page pages paper papers pen pens pencil pencils school schools student students teacher teachers class classes friend friends family families people person man men woman women boy boys girl girls baby babies child children brother brothers sister sisters mother mothers father fathers son sons daughter daughters husband wives wife king kings queen queens apple apples banana bananas orange oranges grape grapes lemon lemons melon melons peach peaches pear pears plum plums berry berries food foods bread rice meat meats milk cheese egg eggs fish chicken pork beef lamb salt sugar coffee tea juice juices drink drinks water waters eat eats ate drink drinks drank sleep sleeps slept dream dreams wake wakes woke walk walks walked run runs ran jump jumps jumped swim swims swam fly flies flew sing sings sang dance dances danced read reads read write writes wrote draw draws drew paint paints painted play plays played work works worked study studies studied learn learns learned teach teaches taught speak speaks spoke listen listens listened hear hears heard look looks looked watch watches watched see sees saw think thinks thought know knows knew understand understands understood remember remembers remembered forget forgets forgot feel feels felt want wants wanted need needs needed like likes liked love loves loved hate hates hated hope hopes hoped wish wishes wished ask asks asked answer answers answered call calls called help helps helped thank thanks thanked welcome welcomes welcomed sorry please hello hi hey yes no ok okay sure right wrong true false good bad nice fine great happy sad angry tired hungry thirsty hot cold warm cool fast slow easy hard difficult busy free ready beautiful pretty ugly clean dirty loud quiet soft hard strong weak young old new big small large little long short high low heavy light dark bright early late today tomorrow yesterday now then always never often sometimes usually already still just only even also too very really quite rather almost nearly mostly mainly really truly actually basically probably possibly certainly definitely maybe perhaps suddenly finally eventually recently currently immediately quickly slowly carefully easily hardly almost already together alone apart away back forward backward upward downward inside outside above below under over across through along around behind beside between among against towards onto upon within without before after since until while during because although however therefore otherwise instead moreover furthermore meanwhile nevertheless nonetheless anyhow anyway besides finally first second third next last other another same different similar opposite equal common special usual normal regular total whole half part piece bit lot many much few little several some any every each both either neither all none one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty hundred thousand million first second third fourth fifth once twice always never ever already yet still just only even also too very really quite rather almost nearly mostly mainly really truly actually basically probably possibly certainly definitely maybe perhaps suddenly finally eventually recently currently immediately quickly slowly carefully easily hardly door doors window windows wall walls floor floors roof roofs room rooms kitchen kitchens bathroom bathrooms bedroom bedrooms living garden gardens street streets road roads city cities town towns village villages country countries world worlds earth planets planet planets solar system systems universe stars star sun moon moons sky skies cloud clouds rain rains snow snows wind winds storm storms thunder lightning rainbow rainbows season seasons spring summer autumn fall winter weather  today tomorrow yesterday morning mornings afternoon afternoons evening evenings night nights day days week weeks month months year years hour hours minute minutes second seconds time times clock clocks watch watches calendar calendars date dates monday tuesday wednesday thursday friday saturday sunday weekend weekends holiday holidays birthday birthdays'
].join(' ').split(' ');

// Normalise: lowercase, strip apostrophes for matching, de-duplicate while
// preserving frequency order.
const DICT: string[] = ((): string[] => {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of WORDS) {
    const w = raw.toLowerCase().replace(/[^a-z]/g, '');
    if (w.length >= 2 && !seen.has(w)) { seen.add(w); out.push(w); }
  }
  return out;
})();

// Only a single insertion, deletion or substitution is eligible. No DP rows
// or temporary substrings on the synchronous keyboard path.
function withinOneEdit(a: string, b: string): boolean {
  if (Math.abs(a.length - b.length) > 1) return false;
  let i = 0;
  let j = 0;
  let edited = false;
  while (i < a.length && j < b.length) {
    if (a.charAt(i) === b.charAt(j)) { i++; j++; continue; }
    if (edited) return false;
    edited = true;
    if (a.length >= b.length) i++;
    if (b.length >= a.length) j++;
  }
  return !edited || (i === a.length && j === b.length);
}

/** Prefix completions first (frequency order), then 1-edit typo neighbours. */
export function englishPredictions(prefixRaw: string, limit: number = 8): string[] {
  const prefix = prefixRaw.toLowerCase().replace(/[^a-z]/g, '');
  if (prefix.length < 1) return [];
  const exact: string[] = [];
  const prefixed: string[] = [];
  for (const word of DICT) {
    if (word === prefix) exact.push(word);
    else if (word.startsWith(prefix)) prefixed.push(word);
    if (exact.length && prefixed.length >= limit) break;
  }
  const out: string[] = exact.concat(prefixed).slice(0, limit);
  if (out.length < Math.min(limit, 3) && prefix.length >= 3) {
    for (const word of DICT) {
      if (out.length >= limit) break;
      if (out.includes(word)) continue;
      if (withinOneEdit(prefix, word)) out.push(word);
    }
  }
  return out;
}
