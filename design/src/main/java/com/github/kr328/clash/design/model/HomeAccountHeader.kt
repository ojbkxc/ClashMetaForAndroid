package com.github.kr328.clash.design.model

/** The existing full-screen sign-in hero owns authentication when shown. */
enum class HomeAccountHeader {
    Icon, Account, Hidden;

    companion object {
        fun resolve(loggedIn: Boolean, signInHero: Boolean): HomeAccountHeader = when {
            signInHero -> Hidden
            loggedIn -> Account
            else -> Icon
        }
    }
}
