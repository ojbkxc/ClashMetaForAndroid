package com.github.kr328.clash.common

import com.topjohnwu.superuser.Shell
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import java.util.ArrayDeque
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Buffer pool for reducing memory allocation in UDP packet processing
 * Thread-safe implementation using ReentrantLock
 */
object BufferPool {
    private const val DEFAULT_BUFFER_SIZE = 8192
    private const val MAX_POOL_SIZE = 64
    
    private val pools = mutableMapOf<Int, ArrayDeque<ByteArray>>()
    private val lock = ReentrantLock()
    
    fun acquire(size: Int = DEFAULT_BUFFER_SIZE): ByteArray {
        return lock.withLock {
            val pool = pools.getOrPut(size) { ArrayDeque() }
            pool.pollFirst() ?: ByteArray(size)
        }
    }
    
    fun release(buffer: ByteArray) {
        val size = buffer.size
        lock.withLock {
            val pool = pools.getOrPut(size) { ArrayDeque() }
            if (pool.size < MAX_POOL_SIZE) {
                pool.add(buffer)
            }
        }
    }
    
    fun clear() {
        lock.withLock {
            pools.clear()
        }
    }
}

/**
 * Privileged jobs are bound to an already authorized libsu shell. The only
 * creation path is the explicit permission action; no job starts a new shell,
 * tests an alternate privilege route, or weakens the device's SELinux policy.
 */
object RootChecker {
    private const val NO_SESSION = "Root session unavailable"
    private const val JOB_TIMEOUT_MS = 45_000L
    private val jobs = RootJobGate()

    private val session = RootSession(
        open = {
            Shell.Builder.create()
                .setContext(Global.application)
                .setTimeout(30L) // libsu's verification timeout is in seconds.
                .build("su")
        },
        liveRoot = { shell -> shell.isAlive && shell.isRoot },
        verifyUid = { shell ->
            val stdout = mutableListOf<String>()
            val stderr = mutableListOf<String>()
            val result = shell.newJob().add("id -u").to(stdout, stderr).exec()
            result.code to stdout.joinToString("\n")
        },
        close = { it.close() },
    )

    fun hasAuthorizedSession(): Boolean = jobs.available && session.current() != null

    /** Called only from the explicit permission button. Never retries a denial. */
    fun requestRoot(): Boolean = jobs.available && session.authorizeFromUserAction()

    fun execute(command: String): Pair<Int, String> = executeScript(listOf(command))

    fun executeScript(commands: List<String>): Pair<Int, String> {
        if (commands.isEmpty()) return 0 to ""
        val shell = session.current() ?: return -1 to NO_SESSION
        val outcome = jobs.run(JOB_TIMEOUT_MS, task = {
            if (session.current() !== shell) return@run -1 to NO_SESSION
            val stdout = mutableListOf<String>()
            val stderr = mutableListOf<String>()
            val result = shell.newJob().add(*commands.toTypedArray()).to(stdout, stderr).exec()
            if (result.code == Shell.Result.JOB_NOT_EXECUTED || !shell.isAlive || !shell.isRoot) {
                session.invalidate(shell)
                -1 to NO_SESSION
            } else result.code to (stdout + stderr).joinToString("\n").trim()
        }, retire = { session.invalidate(shell) })
        return outcome ?: (-1 to NO_SESSION)
    }

    fun executeBatch(commands: List<String>): Pair<Int, String> =
        if (commands.isEmpty()) 0 to "" else execute(commands.joinToString(" && "))

    suspend fun executeParallel(commands: List<String>): List<Pair<Int, String>> = coroutineScope {
        commands.map { command -> async(Dispatchers.IO) { execute(command) } }.awaitAll()
    }

    fun executeWithCachedShell(commands: List<String>): List<Pair<Int, String>> =
        commands.map(::execute)

    fun isIptablesAvailable(): Boolean = execute("iptables -L -n").first == 0

    fun isIp6tablesAvailable(): Boolean = execute("ip6tables -L -n").first == 0

    fun isIpCommandAvailable(): Boolean = execute("ip -V").first == 0
}
