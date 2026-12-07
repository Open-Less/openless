package com.openless.app

import android.content.Context
import android.text.Editable
import android.text.TextWatcher
import android.view.inputmethod.EditorInfo
import android.widget.*
import org.json.JSONArray
import org.json.JSONObject

/** Native settings editor; editing a phrase never inserts it into the foreground application. */
internal object ImePhraseSettings {
    fun add(context:Context,content:LinearLayout,config:JSONObject,saveAccepted:(()->Boolean)?=null,save:()->Unit) {
        val rows=runCatching{ImePhraseCatalog.read(config.optJSONArray("snippets")?:JSONArray()).toMutableList()}.getOrElse{mutableListOf()}
        var editing:String?=null
        content.addView(TextView(context).apply{text="本机常用语（最多64条）：分类、搜索与置顶不上传；正文前缀召回需独立开启。"})
        val query=EditText(context).apply{hint="搜索缩写、分类或正文";imeOptions=EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING}
        content.addView(query)
        val list=LinearLayout(context).apply{orientation=LinearLayout.VERTICAL};content.addView(list)
        val trigger=EditText(context).apply{hint="缩写（a-z/0-9/_，最多24位）"}
        val category=EditText(context).apply{hint="分类（可空，最多32字）"}
        val body=EditText(context).apply{hint="正文；支持 {date}、{time}";minLines=2;maxLines=6;inputType=android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE}
        val pinned=CheckBox(context).apply{text="置顶"}
        for(field in listOf(trigger,category,body)){field.imeOptions=field.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;content.addView(field)}
        content.addView(pinned)
        fun persist():Boolean {
            val previous=config.optJSONArray("snippets")?:JSONArray()
            config.put("snippets",ImePhraseCatalog.array(rows))
            val accepted=saveAccepted?.invoke()?:run{save();true}
            if(!accepted){
                config.put("snippets",previous)
                rows.clear();rows.addAll(runCatching{ImePhraseCatalog.read(previous)}.getOrDefault(emptyList()))
                Toast.makeText(context,"正在恢复配置，未保存常用语；请稍后重试",Toast.LENGTH_LONG).show()
            }
            return accepted
        }
        fun clear(){editing=null;trigger.setText("");category.setText("");body.setText("");pinned.isChecked=false}
        fun render(){
            list.removeAllViews()
            for(row in ImePhraseCatalog.filter(rows,query.text.toString())){
                val line=LinearLayout(context).apply{orientation=LinearLayout.VERTICAL}
                line.addView(TextView(context).apply{text="${if(row.pinned)"★ " else ""}[${row.category.ifEmpty{"未分类"}}] ${row.trigger} = ${row.template}"})
                val actions=LinearLayout(context)
                actions.addView(Button(context).apply{text="编辑";setOnClickListener{editing=row.trigger;trigger.setText(row.trigger);category.setText(row.category);body.setText(row.template);pinned.isChecked=row.pinned}})
                actions.addView(Button(context).apply{text=if(row.pinned)"取消置顶" else "置顶";setOnClickListener{val at=rows.indexOfFirst{it.trigger==row.trigger};if(at>=0){rows[at]=row.copy(pinned=!row.pinned);if(editing==row.trigger)pinned.isChecked=!row.pinned;persist();render()}}})
                actions.addView(Button(context).apply{text="删除";setOnClickListener{rows.removeAll{it.trigger==row.trigger};if(editing==row.trigger)clear();persist();render()}})
                line.addView(actions);list.addView(line)
            }
        }
        content.addView(Button(context).apply{text="保存常用语";setOnClickListener{
            val row=ImePhraseCatalog.Phrase(trigger.text.toString(),body.text.toString(),category.text.toString(),pinned.isChecked)
            if(!ImePhraseCatalog.valid(row)||rows.any{it.trigger==row.trigger&&it.trigger!=editing}||(editing==null&&rows.size>=64)){
                Toast.makeText(context,"格式无效、缩写重复或已达64条",Toast.LENGTH_LONG).show()
            }else{
                val at=rows.indexOfFirst{it.trigger==editing};if(at>=0)rows[at]=row else rows.add(row)
                if(persist()){clear();Toast.makeText(context,"已保存；重新聚焦普通输入框生效",Toast.LENGTH_SHORT).show()};render()
            }
        }})
        content.addView(Button(context).apply{text="取消编辑 / 新建";setOnClickListener{clear()}})
        query.addTextChangedListener(object:TextWatcher{
            override fun beforeTextChanged(s:CharSequence?,start:Int,count:Int,after:Int){}
            override fun onTextChanged(s:CharSequence?,start:Int,before:Int,count:Int){render()}
            override fun afterTextChanged(s:Editable?){}
        })
        render()
    }
}
