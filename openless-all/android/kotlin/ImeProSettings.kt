package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import android.view.View
import android.view.ViewGroup
import android.widget.*
import org.json.JSONArray
import org.json.JSONObject

/** Native opt-in controls. Only the experimental owner reads this configuration. */
internal object ImeProSettings {
    fun add(context:Context, content:LinearLayout, prefs:SharedPreferences) {
        val config=runCatching{JSONObject(prefs.getString("ime_actor_pro","{}")?:"{}")}.getOrElse{JSONObject()}
        fun save(){prefs.edit().putString("ime_actor_pro",config.toString()).apply()}
        fun label(value:String){content.addView(TextView(context).apply{text=value;textSize=14f})}
        label("中文专业功能（重新聚焦生效；仅实验路径，不修改旧 Rime 设置）")
        val schemes=listOf("full","flypy","natural","microsoft","sogou")
        content.addView(Spinner(context).apply {
            adapter=ArrayAdapter(context,android.R.layout.simple_spinner_dropdown_item,listOf("全拼","小鹤双拼","自然码双拼","微软双拼（ing=;）","搜狗双拼（ing=;）"))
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
        for((key,title) in listOf("translation" to "实验翻译输入（源文键盘草稿，默认离线短语）","translation_cloud" to "实验翻译使用已配置 LLM（发送源文，明确选择后开启）","handwriting" to "实验原生手写键盘（轻量有限字形）","t9" to "实验九宫格 T9（2–9 数字键）","traditional" to "实验繁体输出（输入面板可即时切换）","clipboard" to "实验会话剪贴板历史（最多20条，显式导入，非置顶1小时过期）","emoji" to "Emoji 联想（不抢首位）","templates" to "启用 rq 今日日期 / sj 当前时间"))content.addView(Switch(context).apply{text=title;isChecked=config.optBoolean(key,false);setOnCheckedChangeListener{_,value->config.put(key,value);save()}})
        label("自定义短语：每行 缩写=展开文本；支持 {date}、{time}、\\n。最多64条，保存空内容可清除。仅本机存储。")
        val snippets=config.optJSONArray("snippets")?:JSONArray()
        val editor=EditText(context).apply{minLines=3;maxLines=8;inputType=android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE
            imeOptions=imeOptions or android.view.inputmethod.EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            setText((0 until snippets.length()).joinToString("\n"){val s=snippets.getJSONObject(it);s.getString("trigger")+"="+s.getString("template").replace("\n","\\n")})}
        content.addView(editor,LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,ViewGroup.LayoutParams.WRAP_CONTENT))
        content.addView(Button(context).apply{text="保存实验短语";setOnClickListener{
            val values=JSONArray();val seen=mutableSetOf<String>();var valid=true
            editor.text.toString().lineSequence().filter{it.isNotBlank()}.forEach{line->val parts=line.split("=",limit=2)
                if(parts.size!=2||!Regex("[a-z0-9_]{1,24}").matches(parts[0])||!seen.add(parts[0]))valid=false
                else{val template=parts[1].replace("\\n","\n");if(template.isEmpty()||template.codePointCount(0,template.length)>512||template.any{it.isISOControl()&&it!='\n'&&it!='\t'}||template.replace("{date}","").replace("{time}","").any{it=='{'||it=='}'})valid=false
                    values.put(JSONObject().put("trigger",parts[0]).put("template",template))}
            }
            if(valid&&values.length()<=64){config.put("snippets",values);save();Toast.makeText(context,"已保存；重新聚焦普通输入框生效",Toast.LENGTH_SHORT).show()}
            else Toast.makeText(context,"格式无效：检查重复缩写、模板占位符或长度",Toast.LENGTH_LONG).show()
        }})
    }
}
