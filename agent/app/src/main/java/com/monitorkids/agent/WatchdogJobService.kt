package com.monitorkids.agent

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context

class WatchdogJobService : JobService() {

    override fun onStartJob(params: JobParameters?): Boolean {
        if (Config.isEnrolled(this)) {
            AgentService.start(this)
        }
        return false
    }

    override fun onStopJob(params: JobParameters?): Boolean = false

    companion object {
        fun schedule(ctx: Context) {
            val js = ctx.getSystemService(JobScheduler::class.java)
            val job = JobInfo.Builder(1001, ComponentName(ctx, WatchdogJobService::class.java))
                .setPeriodic(15 * 60 * 1000)
                .setPersisted(true)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .build()
            js.schedule(job)
        }
    }
}