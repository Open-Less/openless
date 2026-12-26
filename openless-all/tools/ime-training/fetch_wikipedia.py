import argparse,json,urllib.parse,urllib.request,urllib.error,time,random
API='https://zh.wikipedia.org/w/api.php'
def main():
 p=argparse.ArgumentParser(); p.add_argument('out'); p.add_argument('--pages',type=int,default=500); a=p.parse_args()
 with open(a.out,'w',encoding='utf8') as f:
  for i in range(a.pages):
   q=urllib.parse.urlencode({'action':'query','generator':'random','grnnamespace':0,'grnlimit':1,'prop':'extracts','explaintext':1,'format':'json'})
   try:
    req=urllib.request.Request(API+'?'+q,headers={'User-Agent':'OpenLessIME/0.1 (open-source language-model training)'})
    for attempt in range(4):
     try:
      d=json.load(urllib.request.urlopen(req,timeout=20)); break
     except urllib.error.HTTPError as e:
      if e.code != 429 or attempt == 3: raise
      time.sleep(min(30.0, 2.0 ** attempt + random.random()))
    pages=d.get('query',{}).get('pages',{})
    for x in pages.values():
     t=' '.join(x.get('extract','').split())
     if len(t)>20: f.write(json.dumps({'text':t,'source':'zh-wikipedia','license':'CC-BY-SA-4.0','split':'train'},ensure_ascii=False)+'\n')
   except Exception as e: print('skip',i,e)
   time.sleep(.5)
if __name__=='__main__': main()
