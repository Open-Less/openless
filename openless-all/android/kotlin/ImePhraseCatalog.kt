package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/** Local-only configuration, not a clipboard reader or a host-write authority. */
internal object ImePhraseCatalog {
    data class Phrase(val trigger:String, val template:String, val category:String="", val pinned:Boolean=false) {
        fun json():JSONObject=JSONObject().put("trigger",trigger).put("template",template).put("category",category).put("pinned",pinned)
    }
    fun valid(p:Phrase):Boolean=Regex("[a-z0-9_]{1,24}").matches(p.trigger) &&
        p.template.isNotEmpty() && p.template.codePointCount(0,p.template.length)<=512 &&
        p.template.none{it.isISOControl()&&it!='\n'&&it!='\t'} &&
        p.template.replace("{date}","").replace("{time}","").none{it=='{'||it=='}'} &&
        p.category.codePointCount(0,p.category.length)<=32 && p.category.none{it.isISOControl()}
    fun read(array:JSONArray):List<Phrase> {
        require(array.length()<=64)
        val result=(0 until array.length()).map{index->
            val row=array.getJSONObject(index)
            require(row.keys().asSequence().all{it in setOf("trigger","template","category","pinned")})
            require(row.get("trigger") is String && row.get("template") is String)
            require(!row.has("category") || row.get("category") is String)
            require(!row.has("pinned") || row.get("pinned") is Boolean)
            Phrase(row.getString("trigger"),row.getString("template"),row.optString("category",""),row.optBoolean("pinned",false))
        }
        require(result.all(::valid)&&result.map{it.trigger}.distinct().size==result.size)
        return result
    }
    fun filter(rows:List<Phrase>,query:String,category:String=""):List<Phrase> {
        val q=query.lowercase(Locale.ROOT)
        return rows.filter{(category.isEmpty()||it.category==category)&&
            (q.isEmpty()||listOf(it.trigger,it.template,it.category).any{part->part.lowercase(Locale.ROOT).contains(q)})}
            .sortedBy{!it.pinned}
    }
    fun array(rows:List<Phrase>):JSONArray=JSONArray().also{array->rows.forEach{array.put(it.json())}}
}
