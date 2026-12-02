package app.kavi.reader.auth

import android.app.Service
import android.content.Intent
import android.os.IBinder

/** Authenticator binder service (the system AccountManager calls it itself). */
class AuthenticatorService : Service() {
    private lateinit var authenticator: Authenticator

    override fun onCreate() {
        super.onCreate()
        authenticator = Authenticator(this)
    }

    override fun onBind(intent: Intent?): IBinder? = authenticator.iBinder
}
