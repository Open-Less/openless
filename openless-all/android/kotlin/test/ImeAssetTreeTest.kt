package com.openless.app

import org.junit.Assert.*
import org.junit.Test
import java.nio.file.Files

class ImeAssetTreeTest {
    @Test fun repairedAssetsInvalidateAnOldPrebuiltStampEvenWhenBundleVersionIsUnchanged() {
        val original=ImeAssetTree.prebuiltStamp("v2",1000)
        assertEquals(original,ImeAssetTree.prebuiltStamp("v2",1000))
        assertNotEquals(original,ImeAssetTree.prebuiltStamp("v2",2000))
        assertNotEquals("v2",ImeAssetTree.prebuiltStamp("v2",1000))
    }
    @Test fun nestedRimeDictionariesResumePartialInstallAndMarkerIsLast() {
        val files=linkedMapOf("rime/en_dicts/base.dict.yaml" to "english", "rime/cn_dicts/base.dict.yaml" to "中文", "rime/schema.yaml" to "schema", "rime/openless-mobile-assets-v2" to "v2")
        val opened=mutableListOf<String>()
        val target=Files.createTempDirectory("ime-assets-").toFile()
        try {
            fun list(path:String):Array<String> = files.keys.filter{it.startsWith("$path/")}.map{it.removePrefix("$path/").substringBefore('/')}.distinct().toTypedArray()
            fun open(path:String):java.io.InputStream {opened+=path;return files.getValue(path).byteInputStream()}
            val partial=java.io.File(target,"en_dicts").apply{mkdirs()}
            java.io.File(partial,"base.dict.yaml.tmp").writeText("interrupted")
            ImeAssetTree.stage("rime",target,::list,::open,"openless-mobile-assets-v2")
            assertEquals("english",java.io.File(target,"en_dicts/base.dict.yaml").readText())
            assertEquals("中文",java.io.File(target,"cn_dicts/base.dict.yaml").readText())
            assertEquals("rime/openless-mobile-assets-v2",opened.last())
            assertFalse(java.io.File(target,"en_dicts/base.dict.yaml.tmp").exists())
            opened.clear();ImeAssetTree.stage("rime",target,::list,::open,"openless-mobile-assets-v2")
            assertTrue(opened.isEmpty())
            java.io.File(target,"cn_dicts/base.dict.yaml").delete()
            ImeAssetTree.stage("rime",target,::list,::open,"openless-mobile-assets-v2")
            assertEquals(listOf("rime/cn_dicts/base.dict.yaml"),opened)
        } finally {target.deleteRecursively()}
    }
}
