package org.openvietgis.secure

import android.app.Activity
import android.content.Intent
import android.content.pm.verify.domain.DomainVerificationManager
import android.content.pm.verify.domain.DomainVerificationUserState
import android.net.Uri
import android.os.Build
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.BinaryMessenger

/** Candidate Android verified app-link bridge. No token storage, no browser cookies. */
class MobileAppLinks(private val activity: Activity, messenger: BinaryMessenger, private val host: String) {
    private val channel = MethodChannel(messenger, "org.openvietgis/mobile_identity_links")
    private var pending: String? = null
    private var waiting = false

    init {
        channel.setMethodCallHandler { call, result ->
            when (call.method) {
                "verifiedOrigin" -> result.success(if (verified()) "https://$host" else null)
                "openAuthorization" -> {
                    val raw = call.argument<String>("url")
                    val uri = raw?.let { Uri.parse(it) }
                    if (!verified() || uri == null || !valid(uri, "/mobile/authorize") ||
                        uri.fragment != null || uri.query == null) {
                        result.error("UNVERIFIED_LINK", "Verified HTTPS association required", null)
                    } else {
                        pending = null
                        waiting = true
                        try {
                            val intent = Intent(Intent.ACTION_VIEW, uri)
                            intent.addCategory(Intent.CATEGORY_BROWSABLE)
                            activity.startActivity(intent)
                            result.success(true)
                        } catch (_: Exception) {
                            waiting = false
                            result.error("BROWSER_UNAVAILABLE", "Unable to open authorization", null)
                        }
                    }
                }
                "takeCallback" -> {
                    val value = if (verified() && waiting) pending else null
                    if (value != null) waiting = false
                    pending = null
                    result.success(value)
                }
                "cancel" -> { waiting = false; pending = null; result.success(null) }
                else -> result.notImplemented()
            }
        }
    }

    private fun verified(): Boolean {
        if (Build.VERSION.SDK_INT < 31) return false
        return try {
            val manager = activity.getSystemService(DomainVerificationManager::class.java)
            val state = manager?.getDomainVerificationUserState(activity.packageName)
            state?.isLinkHandlingAllowed == true &&
                state.hostToStateMap[host] == DomainVerificationUserState.DOMAIN_STATE_VERIFIED
        } catch (_: Exception) { false }
    }

    private fun valid(uri: Uri, path: String): Boolean =
        uri.scheme == "https" && uri.host == host && uri.encodedAuthority == host &&
            uri.encodedPath == path && uri.userInfo == null

    fun receive(intent: Intent?) {
        if (intent?.action != Intent.ACTION_VIEW) return
        val uri = intent.data ?: return
        if (!valid(uri, "/mobile/callback")) return
        val raw = uri.toString()
        if (waiting && verified() && uri.query == null &&
            !uri.fragment.isNullOrEmpty() && raw.length <= 8192 && pending == null) {
            pending = raw
        }
        // Never retain callback data in the Activity intent or logs.
        intent.data = null
    }

    fun close() {
        waiting = false
        pending = null
        channel.setMethodCallHandler(null)
    }
}
