package com.openless.app

import android.content.SharedPreferences

/** One owner for the letter area; space cursor and delete gestures are independent. */
internal enum class ImeLetterGestureMode { NormalTap, Glide, OverlayHandwriting, SwipeCursor;
    companion object {
        fun read(prefs:SharedPreferences):ImeLetterGestureMode =
            entries.firstOrNull{it.name==prefs.getString("ime_letter_gesture_mode",null)}
                ?: if(prefs.getBoolean("ime_actor_glide",false))Glide else NormalTap
    }
}
