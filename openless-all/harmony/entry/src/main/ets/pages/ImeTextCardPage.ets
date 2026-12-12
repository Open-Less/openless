import { common } from '@kit.AbilityKit';
import { LengthMetricsUnit } from '@kit.ArkUI';
import { image } from '@kit.ImageKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { systemShare } from '@kit.ShareKit';

/** Deterministic local Canvas template; no prompt or image generation service. */
@Entry({useSharedStorage:true})
@Component
struct ImeTextCardPage {
  @LocalStorageLink('cardText') text:string='';
  @State private status:string='仅本地排版；不会写入输入框。';
  @State private cardHeight:number=640;
  @State private ready:boolean=false;
  @State private busy:boolean=false;
  private canvas:CanvasRenderingContext2D=new CanvasRenderingContext2D(new RenderingContextSettings(true),LengthMetricsUnit.PX);
  private lines:string[]=[];
  private prepare():void {
    this.ready=false;
    if(!this.text.trim()||Array.from(this.text).length>1024){this.status='无有效选区或草稿';return;}
    const c=this.canvas;c.font='40px HarmonyOS Sans';
    const lines:string[]=[];let line='';
    // Keep combining sequences/variation selectors/ZWJ emoji together when wrapping.
    const clusters:string[]=[];let join=false;
    for(const scalar of Array.from(this.text)){
      const cp=scalar.codePointAt(0)||0;
      if(clusters.length&&(join||cp===0x200d||(cp>=0x300&&cp<=0x36f)||(cp>=0xfe00&&cp<=0xfe0f)||(cp>=0x1f3fb&&cp<=0x1f3ff)))clusters[clusters.length-1]+=scalar;
      else clusters.push(scalar);
      join=cp===0x200d;
    }
    for(const cluster of clusters){
      if(cluster==='\n'){lines.push(line);line='';continue;}
      if(c.measureText(line+cluster).width>896&&line){lines.push(line);line='';}
      if(c.measureText(cluster).width>896){this.status='单个字形过宽，请减少内容';return;}
      line+=cluster;
    }
    lines.push(line);
    if(lines.length>53){this.status='文字过长，请减少内容';return;}
    this.lines=lines;this.cardHeight=Math.max(640,lines.length*52+320);
    // Canvas resizing clears pixels; draw after the native area has settled.
    setTimeout(()=>{this.draw();},0);
  }
  private draw():void {
    const c=this.canvas;c.fillStyle='#eef2f9';c.fillRect(0,0,1080,this.cardHeight);
    c.fillStyle='#ffffff';c.fillRect(48,48,984,this.cardHeight-96);
    c.fillStyle='#3164ae';c.fillRect(92,100,80,8);
    c.fillStyle='#222d3d';c.font='40px HarmonyOS Sans';c.textBaseline='top';
    this.lines.forEach((line:string,index:number)=>{c.fillText(line,92,160+52*index);});this.ready=true;
  }
  private async exportCard(share:boolean):Promise<void> {
    if(!this.ready||this.busy)return;this.busy=true;
    const context=this.getUIContext().getHostContext() as common.UIAbilityContext;
    let pixel:image.PixelMap|undefined=undefined;
    let packer:image.ImagePacker|undefined=undefined;
    let fd:fileIo.File|undefined=undefined;
    try {
      pixel=this.canvas.getPixelMap(0,0,1080,this.cardHeight);packer=image.createImagePacker();
      const dir=context.filesDir+'/ime-cards';try{fileIo.mkdirSync(dir);}catch(_){}
      const path=dir+'/card-'+Date.now().toString()+'.png';
      fd=fileIo.openSync(path,fileIo.OpenMode.CREATE|fileIo.OpenMode.READ_WRITE);
      await packer.packToFile(pixel,fd.fd,{format:'image/png',quality:100});
      fileIo.closeSync(fd);fd=undefined;
      this.status='已保存至应用本地 ime-cards 目录；可通过系统分享导出。';
      if(share){
        const data=new systemShare.SharedData({utd:'general.png',uri:fileUri.getUriFromPath(path),title:'本地文字卡片'});
        await new systemShare.ShareController(data).show(context,{});
        this.status='已打开系统分享；未尝试插入宿主。';
      }
    }catch(_){this.status='保存或系统分享不可用；未写入宿主、未自动重试。';}
    finally{try{if(fd)fileIo.closeSync(fd);}catch(_){}if(packer)await packer.release().catch(()=>{});if(pixel)await pixel.release().catch(()=>{});this.busy=false;}
  }
  build(){
    Column({space:12}){
      Text('本地文字卡片预览').fontSize(22)
      Text(this.status).fontSize(14)
      Scroll(){Canvas(this.canvas).width(this.getUIContext().px2vp(1080)).height(this.getUIContext().px2vp(this.cardHeight)).onReady(()=>{this.prepare();}).onAreaChange(()=>{if(this.lines.length)this.draw();})}.layoutWeight(1).width('100%').scrollable(ScrollDirection.Free)
      Row({space:12}){
        Button('保存到本地').enabled(this.ready&&!this.busy).onClick(()=>{this.exportCard(false);})
        Button('系统分享').enabled(this.ready&&!this.busy).onClick(()=>{this.exportCard(true);})
      }
      Text('鸿蒙不假设宿主支持图片插入；使用本地保存或系统分享。').fontSize(12)
    }.padding(16).height('100%').width('100%')
  }
}
