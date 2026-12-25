package app.hizou.library

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.webkit.WebView
import java.util.Locale

/**
 * The page needs Android System WebView 111 or newer (2023). With an older one it stays black, or loses its colors.
 * Phones update it by themselves through the Play Store, but one where that was switched off keeps the one it was sold with.
 * So this is said in a window of Android's own, which doesn't need the page.
 */
object OldWebView {
    private const val LEAST = 111

    fun tell(on: Activity, page: WebView) {
        val now = Regex("Chrome/(\\d+)").find(page.settings.userAgentString)?.groupValues?.get(1)?.toIntOrNull() ?: return
        if (now >= LEAST) return
        val (text, update, close) = words("Hizou")
        val window = AlertDialog.Builder(on, android.R.style.Theme_DeviceDefault_Dialog_Alert).setMessage(text).setNegativeButton(close, null)
        val store = WebView.getCurrentWebViewPackage()?.packageName?.let { Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=$it")) }
        if (store != null) window.setPositiveButton(update) { _, _ -> runCatching { on.startActivity(store) } }
        page.post { if (!on.isFinishing) window.show() }
    }

    private fun words(app: String): Triple<String, String, String> = when (Locale.getDefault().language) {
        "de" -> Triple("„Android System WebView“ auf diesem Handy ist zu alt für $app. Aktualisiere es im Play Store und öffne $app dann noch einmal.", "Aktualisieren", "Schließen")
        "es" -> Triple("“Android System WebView” es demasiado antiguo en este teléfono para $app. Actualízalo en Play Store y vuelve a abrir $app.", "Actualizar", "Cerrar")
        "ru" -> Triple("«Android System WebView» на этом телефоне слишком старой версии для $app. Обновите его в Play Маркете и откройте $app снова.", "Обновить", "Закрыть")
        "zh" -> Triple("这部手机上的“Android System WebView”版本太旧，$app 无法正常显示。请在 Play 商店中更新它，然后重新打开 $app。", "更新", "关闭")
        "ja" -> Triple("このスマートフォンの「Android System WebView」は古すぎるため、$app を表示できません。Play ストアで更新してから、$app をもう一度開いてください。", "更新", "閉じる")
        "ko" -> Triple("이 휴대전화의 ‘Android System WebView’가 너무 오래되어 $app 화면을 표시할 수 없습니다. Play 스토어에서 업데이트한 다음 $app 앱을 다시 여세요.", "업데이트", "닫기")
        else -> Triple("“Android System WebView” on this phone is too old for $app. Update it in the Play Store, then open $app again.", "Update", "Close")
    }
}
