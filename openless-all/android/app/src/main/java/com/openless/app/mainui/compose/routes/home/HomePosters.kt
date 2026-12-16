package com.openless.app.mainui.compose.routes.home

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import com.openless.app.mainui.compose.designsystem.OpenLessPosters
import com.openless.app.mainui.compose.designsystem.PosterCopy
import com.openless.app.mainui.compose.designsystem.PosterIllustration

private val introductions = listOf(
    PosterCopy("按住说话，松手即写", "在任意应用唤起键盘，自动识别并整理为自然表达", "键盘示例：口语精简、顶部麦克风和中英文按键"),
    PosterCopy("按场景切换表达风格", "口语精简、正式书信与技术文档一键切换", "润色示例：明天下午三点同步移动端设计稿。"),
    PosterCopy("端到端加密云同步", "个人词典与自定义风格在多设备间安全流转", "个人词典示例：OpenLess、SenseVoice、SwiftUI、液态玻璃"),
)

@Composable
internal fun HomePosters() {
    OpenLessPosters(
        copy = introductions,
        modifier = Modifier.testTag(HomeRouteSemantics.HERO),
        stageModifier = Modifier.testTag(HomeRouteSemantics.STAGE),
        pagesModifier = Modifier.testTag(HomeRouteSemantics.PAGES),
    ) { index, wave -> PosterIllustration(index, wave) }
}
