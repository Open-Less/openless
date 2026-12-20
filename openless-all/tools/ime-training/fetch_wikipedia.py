import argparse,json,urllib.parse,urllib.request,time
API='https://zh.wikipedia.org/w/api.php'
def main():
 p=argparse.ArgumentParser(); p.add_argument('out'); p.add_argument('--pages',type=int,default=500); a=p.parse_args()
 with open(a.out,'w',encoding='utf8') as f:
  for i in range(a.pages):
   q=urllib.parse.urlencode({'action':'query','generator':'random','grnnamespace':0,'grnlimit':1,'prop':'extracts','explaintext':1,'format':'json'})
   try:
    d=json.load(urllib.request.urlopen(urllib.request.Request(API+'?'+q,headers={'User-Agent':'OpenLessIME/0.1 research'}),timeout=20)); pages=d.get('query',{}).get('pages',{})
    for x in pages.values():
     t=' '.join(x.get('extract','').split())
     if len(t)>20: f.write(json.dumps({'text':t,'source':'zh-wikipedia','license':'CC-BY-SA-4.0','split':'train'},ensure_ascii=False)+'\n')
   except Exception as e: print('skip',i,e)
   time.sleep(.05)
if __name__=='__main__': main()
