package com.openless.app.mainui.compose.bridge

import com.openless.app.mainui.core.NativeErrors
import java.util.concurrent.RejectedExecutionException
import org.json.JSONException

internal object Issue14UiErrorMapper {
    fun map(error: Throwable): Issue14UiError = when (error) {
        is LinkageError -> Issue14UiError.NativeUnavailable
        is RejectedExecutionException -> Issue14UiError.ExecutorRejected(detail(error))
        is IllegalArgumentException,
        is IllegalStateException,
        is JSONException -> Issue14UiError.ContractViolation(detail(error))
        else -> Issue14UiError.OperationFailed(detail(error))
    }

    private fun detail(error: Throwable): String = NativeErrors.message(error).take(400)
}
