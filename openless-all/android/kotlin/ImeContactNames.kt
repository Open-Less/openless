package com.openless.app

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract
import android.util.AtomicFile
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

/** One independent, local-only source group. Never passed to ASR/provider/settings sync. */
internal object ImeContactNames {
    private var epoch=0L
    @Volatile private var publishedGeneration = 0L
    private var cachedGroup: Pair<File, JSONObject?>? = null
    private fun file(context:Context)=AtomicFile(File(context.noBackupFilesDir,"ime-contact-names-v1.json"))
    fun permitted(context:Context)=runCatching{context.checkSelfPermission(Manifest.permission.READ_CONTACTS)==PackageManager.PERMISSION_GRANTED}.getOrDefault(false)
    class Lease(private val context:Context) {
        private val initialGeneration = publishedGeneration
        private val initiallyPermitted = permitted(context)
        private var revoked=false
        @Synchronized fun valid():Boolean {
            if (publishedGeneration != initialGeneration || permitted(context) != initiallyPermitted) revoked = true
            return !revoked
        }
    }
    fun lease(context:Context)=Lease(context.applicationContext)
    @Synchronized fun cancelImports():Long { epoch++;return epoch }
    @Synchronized fun cancelImport(token: Long) { if (token == epoch) epoch++ }
    @Synchronized fun isCurrent(token:Long)=token==epoch
    @Synchronized fun clear(context:Context) {
        epoch++; publishedGeneration++; cachedGroup = null; file(context).delete()
    }
    private fun group(context:Context):JSONObject? {
        if(!permitted(context))return null
        val f = file(context)
        cachedGroup?.takeIf { it.first == f.baseFile }?.let { return it.second }
        val parsed = runCatching {
            if (f.baseFile.length() > 131072) null else JSONObject(f.openRead().bufferedReader().use { it.readText() })
        }.getOrNull()
        cachedGroup = f.baseFile to parsed
        return parsed
    }
    @Synchronized fun stamp(context:Context):String = if(!permitted(context))"denied" else group(context)?.optString("generation")?:"empty"
    @Synchronized fun names(context:Context):List<String> {
        val group=group(context)?:return emptyList()
        if(group.optString("source")!="contacts_local_v1")return emptyList()
        val rows=group.optJSONArray("names")?:return emptyList()
        if(rows.length()>256)return emptyList()
        return normalize((0 until rows.length()).mapNotNull{rows.opt(it) as? String})
    }
    fun normalize(names:List<String>):List<String> = names.asSequence().take(2048).map{it.trim()}
        .filter{it.isNotEmpty()&&it.length<=128&&it.codePointCount(0,it.length)<=64&&it.none{c->c.isISOControl()}&&it.codePoints().noneMatch{point->point in 0xD800..0xDFFF}}
        .distinct().take(256).toList()
    /** Caller already obtained explicit UI consent; projection reads NO numbers, email, IDs or photos. */
    fun query(context:Context):List<String> {
        check(permitted(context))
        val names=mutableListOf<String>()
        context.contentResolver.query(ContactsContract.Contacts.CONTENT_URI,
            arrayOf(ContactsContract.Contacts.DISPLAY_NAME_PRIMARY),null,null,null)?.use{cursor->
            var scanned=0
            while(scanned++<2048&&cursor.moveToNext())if(!cursor.isNull(0))names.add(cursor.getString(0))
        } ?: error("contacts_unavailable")
        check(permitted(context))
        return normalize(names)
    }
    @Synchronized fun save(context:Context,token:Long,names:List<String>):Boolean {
        if(token!=epoch||!permitted(context))return false
        val validNames = normalize(names)
        if (validNames.isEmpty()) return false
        val json=JSONObject().put("source","contacts_local_v1").put("generation",UUID.randomUUID().toString()).put("names",JSONArray(validNames))
        val f=file(context);val stream=f.startWrite()
        try{stream.write(json.toString().toByteArray(Charsets.UTF_8));f.finishWrite(stream)}catch(e:Exception){f.failWrite(stream);throw e}
        publishedGeneration++
        if(!permitted(context)){cachedGroup=null;f.delete();return false}
        cachedGroup = f.baseFile to json
        return true
    }
    /** Preserve decoder order and append context completions without dropping the long tail. */
    fun complete(raw:String,decoded:List<String>,names:List<String>):List<String> {
        if(raw.isEmpty())return decoded.take(128)
        val base=decoded.take(8);val prefixes=(base+raw).filter{it.isNotEmpty()}
        val extra=names.filter{n->prefixes.any{p->n.startsWith(p,ignoreCase=true)&&n!=p}}.take(8)
        return (decoded.take(120)+extra+decoded.drop(120)).distinct().take(128)
    }
}
