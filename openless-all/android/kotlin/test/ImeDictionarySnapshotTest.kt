package com.openless.app

import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class ImeDictionarySnapshotTest {
    @get:Rule val temp = TemporaryFolder()

    @Test fun missingOrEmptyPredictionFallsBackUntilNextSelection() {
        val shared = temp.root
        val snapshot = temp.newFolder("public-updates-v1", "current")
        snapshot.resolve("marker").createNewFile()
        fun selected() = ImeDictionarySnapshot.select(shared, snapshot.absolutePath, "marker")
        assertEquals(shared.absolutePath, selected())
        val prediction = snapshot.resolve("predict.db")
        prediction.createNewFile()
        assertEquals(shared.absolutePath, selected())
        prediction.writeBytes(byteArrayOf(1))
        assertEquals(snapshot.absolutePath, selected())
    }

    @Test fun markerAndDirectoryChecksRemainIndependent() {
        val shared = temp.root
        val snapshot = temp.newFolder("public-updates-v1", "current")
        snapshot.resolve("predict.db").writeBytes(byteArrayOf(1))
        assertEquals(shared.absolutePath, ImeDictionarySnapshot.select(shared, snapshot.absolutePath, "marker"))
        assertEquals(snapshot.absolutePath, ImeDictionarySnapshot.select(shared, snapshot.absolutePath, null))
        val outside = temp.newFolder("other")
        outside.resolve("predict.db").writeBytes(byteArrayOf(1))
        for (path in listOf(outside.absolutePath, snapshot.resolve("../../other").absolutePath, shared.absolutePath)) {
            assertEquals(shared.absolutePath, ImeDictionarySnapshot.select(shared, path, null))
        }
    }
}
