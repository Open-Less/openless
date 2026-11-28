package com.openless.app.mainui.core

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** Structural retention only: this does not certify working overlay/IME ports. */
class NativeManifestRetentionTest {
    private val androidNs = "http://schemas.android.com/apk/res/android"
    private fun root() = File(System.getProperty("openless.android.project", "..") ?: "..")
    private fun document() = DocumentBuilderFactory.newInstance().apply {
        isNamespaceAware = true
        setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
        isExpandEntityReferences = false
    }.newDocumentBuilder().parse(File(root(), "app/src/main/AndroidManifest.xml"))
    private fun attr(element: Element, key: String) = element.getAttributeNS(androidNs, key)
    private fun component(tag: String, name: String): Element {
        val nodes = document().getElementsByTagName(tag)
        return (0 until nodes.length).map { nodes.item(it) as Element }
            .single { attr(it, "name") == name }
    }

    @Test fun overlayAndImeArePreservedAsNativeServices() {
        val overlay = component("service", ".OpenLessOverlayService")
        assertEquals("false", attr(overlay, "exported"))
        assertEquals("microphone", attr(overlay, "foregroundServiceType"))
        val nativeCapture = component("service", ".mainui.capture.MicrophoneCaptureService")
        assertEquals("false", attr(nativeCapture, "exported"))
        assertEquals("microphone", attr(nativeCapture, "foregroundServiceType"))
        val runtime = component("service", ".OpenLessRuntimeService")
        assertEquals("specialUse", attr(runtime, "foregroundServiceType"))
        val properties = runtime.getElementsByTagName("property")
        assertTrue((0 until properties.length).map { properties.item(it) as Element }.any {
            attr(it, "name") == "android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE" && attr(it, "value").isNotBlank()
        })
        val ime = component("service", ".OpenLessImeService")
        assertEquals("true", attr(ime, "exported"))
        assertEquals("android.permission.BIND_INPUT_METHOD", attr(ime, "permission"))
        val actions = ime.getElementsByTagName("action")
        assertTrue((0 until actions.length).map { actions.item(it) as Element }.any {
            attr(it, "name") == "android.view.InputMethod"
        })
        val metadata = ime.getElementsByTagName("meta-data")
        assertTrue((0 until metadata.length).map { metadata.item(it) as Element }.any {
            attr(it, "name") == "android.view.im" && attr(it, "resource") == "@xml/openless_ime_method"
        })
    }

    @Test fun overlayPermissionsAndAccessibilityBoundaryAreNotDropped() {
        val permissions = document().getElementsByTagName("uses-permission")
        val names = (0 until permissions.length).map { attr(permissions.item(it) as Element, "name") }.toSet()
        for (required in listOf("SYSTEM_ALERT_WINDOW", "RECORD_AUDIO", "FOREGROUND_SERVICE",
            "FOREGROUND_SERVICE_MICROPHONE", "FOREGROUND_SERVICE_SPECIAL_USE", "POST_NOTIFICATIONS")) {
            assertTrue("Missing permission declaration: $required", "android.permission.$required" in names)
        }
        val service = component("service", ".OpenLessAccessibilityService")
        assertEquals(":accessibility", attr(service, "process"))
        assertEquals("android.permission.BIND_ACCESSIBILITY_SERVICE", attr(service, "permission"))
        assertEquals(":accessibility", attr(component("receiver", ".OpenLessAccessibilityCommandReceiver"), "process"))
        assertEquals("false", attr(component("activity", ".OverlayPermissionActivity"), "exported"))
        assertEquals("false", attr(component("activity", ".MicrophonePermissionActivity"), "exported"))
    }
}
