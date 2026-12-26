package com.openless.app.mainui.screens

import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

class NativeModelFormattingTest {
    @Test fun binaryUnitsMatchTheirNumericValuesAtEveryBoundaryIncludingVeryLargeModels(){
        val before=Locale.getDefault()
        try {
            Locale.setDefault(Locale.US)
            for((bytes,label) in listOf(0L to "0 B",1023L to "1023 B",1024L to "1.0 KiB",1536L to "1.5 KiB",
                1_048_576L to "1.0 MiB",1_073_741_824L to "1.0 GiB",1_099_511_627_776L to "1.0 TiB",Long.MAX_VALUE to "8.0 EiB"))
                assertEquals(label,NativeModelFormatting.bytes(bytes))
            assertThrows(IllegalArgumentException::class.java){NativeModelFormatting.bytes(-1)}
        } finally {Locale.setDefault(before)}
    }
}
