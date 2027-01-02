package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.view.View
import android.widget.*
import org.json.JSONObject

/** Native opt-in controls. Only the experimental owner reads this configuration. */
internal object ImeProSettings {
    fun add(context:Context, content:LinearLayout, prefs:SharedPreferences) {
        val config=runCatching{JSONObject(prefs.getString("ime_actor_pro","{}")?:"{}")}.getOrElse{JSONObject()}
        config.remove("traditional")
        fun save(){prefs.edit().putString("ime_actor_pro",config.toString()).apply()}
        content.addView(Switch(context).apply {
            text="繁体输出（全键盘统一；重新聚焦生效，工具栏可即时切换）"
            isChecked=ImeScriptPreference.read(context)
            setOnCheckedChangeListener{_,value->ImeScriptPreference.write(context,value)}
        })
        fun label(value:String){content.addView(TextView(context).apply{text=value;textSize=14f})}
        label("中文专业功能（重新聚焦生效；仅实验路径，不修改旧 Rime 设置）")
        val schemes=listOf("full","flypy","natural","microsoft","sogou","wubi86","wubi98","abc","pyjj","ziguang")
        content.addView(Spinner(context).apply {
            adapter=ArrayAdapter(context,android.R.layout.simple_spinner_dropdown_item,listOf("全拼","小鹤双拼","自然码双拼","微软双拼（ing=;）","搜狗双拼（ing=;）","五笔86（四码后显式选择）","五笔98（四码后显式选择）","智能 ABC 双拼","拼音加加双拼","紫光双拼（ing=;）"))
            setSelection(schemes.indexOf(config.optString("scheme","full")).coerceAtLeast(0))
            onItemSelectedListener=object:AdapterView.OnItemSelectedListener{
                override fun onNothingSelected(parent:AdapterView<*>?){}
                override fun onItemSelected(parent:AdapterView<*>?,view:View?,position:Int,id:Long){config.put("scheme",schemes[position]);save()}
            }
        })
        listOf("z/zh","c/ch","s/sh","l/n","f/h","an/ang","en/eng","in/ing","ian/iang","uan/uang").forEachIndexed{bit,name->
            content.addView(Switch(context).apply{text="实验模糊音 $name";isChecked=config.optInt("fuzzy",0) and (1 shl bit)!=0
                setOnCheckedChangeListener{_,enabled->val mask=config.optInt("fuzzy",0);config.put("fuzzy",if(enabled)mask or (1 shl bit)else mask and (1 shl bit).inv());save()}
            })
        }
        val weight=TextView(context);content.addView(weight)
        content.addView(SeekBar(context).apply{max=49;progress=(config.optInt("penalty",800)/100-1).coerceIn(0,49);weight.text="模糊惩罚：${(progress+1)*100}（越高越保守）"
            setOnSeekBarChangeListener(object:SeekBar.OnSeekBarChangeListener{
                override fun onStartTrackingTouch(bar:SeekBar?){}
                override fun onStopTrackingTouch(bar:SeekBar?){}
                override fun onProgressChanged(bar:SeekBar?,value:Int,fromUser:Boolean){weight.text="模糊惩罚：${(value+1)*100}（越高越保守）";if(fromUser){config.put("penalty",(value+1)*100);save()}}
            })
        })
        for((key,title) in listOf("ai_panel" to "实验统一 AI 面板（逐次确认发送，结果仅预览）","clipboard_auto" to "自动推荐本机剪贴板历史（还须启用实验剪贴板；不自动读取系统剪贴板）","translation" to "实验翻译输入（源文键盘草稿，默认离线短语）","translation_cloud" to "实验翻译使用已配置 LLM（发送源文，明确选择后开启）","handwriting" to "本地汉字手写键盘（9573 字形，按笔顺单字识别）","t9" to "实验九宫格 T9（2–9 数字键）","clipboard" to "实验会话剪贴板历史（最多20条，显式导入，非置顶1小时过期）","emoji" to "Emoji 联想（不抢首位）","templates" to "启用 rq 今日日期 / sj 当前时间"))content.addView(Switch(context).apply{text=title;isChecked=config.optBoolean(key,false);setOnCheckedChangeListener{_,value->config.put(key,value);save()}})
        content.addView(Button(context).apply{text="联系人本地词库：授权导入 / 整组删除（不上传 ASR）";setOnClickListener{context.startActivity(android.content.Intent(context,ImeContactsActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))}})
    }
}
