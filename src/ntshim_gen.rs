//! Generated ntoskrnl import table — DO NOT EDIT BY HAND.
//! Regenerated from /tmp/dxg_imports.json by gen_ntshim.py.
//! Hand-written implementations live in ntshim_impl.rs; the
//! rest are macro-generated logging stubs (crate::shim_fn!).

/// Look up a shimmed import by (lowercased module, exact export name).
pub fn lookup(module: &str, name: &str) -> Option<u64> {
    match (module, name) {
        ("hal.dll", "KeQueryPerformanceCounter") => Some(crate::ntshim_impl::shim_KeQueryPerformanceCounter as *const () as u64),
        ("hal.dll", "x86BiosCall") => Some(shim_x86BiosCall as *const () as u64),
        ("hal.dll", "KeStallExecutionProcessor") => Some(crate::ntshim_impl::shim_KeStallExecutionProcessor as *const () as u64),
        ("hal.dll", "HalGetBusDataByOffset") => Some(crate::ntshim_impl::shim_HalGetBusDataByOffset as *const () as u64),
        ("hal.dll", "HalSetBusDataByOffset") => Some(crate::ntshim_impl::shim_HalSetBusDataByOffset as *const () as u64),
        ("wmilib.sys", "WmiSystemControl") => Some(shim_WmiSystemControl as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrQueryMetadata") => Some(shim_KsrQueryMetadata as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrFreePersistedMemory") => Some(shim_KsrFreePersistedMemory as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrClaimPersistedMemory") => Some(shim_KsrClaimPersistedMemory as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrEnumeratePersistedMemory") => Some(shim_KsrEnumeratePersistedMemory as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrPersistMemoryWithMetadata") => Some(shim_KsrPersistMemoryWithMetadata as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrGetFirmwareInformation") => Some(shim_KsrGetFirmwareInformation as *const () as u64),
        ("ext-ms-win-ntos-ksr-l1-1-3.dll", "KsrMdlToMemoryRuns") => Some(shim_KsrMdlToMemoryRuns as *const () as u64),
        ("ntoskrnl.exe", "KeAcquireInStackQueuedSpinLockAtDpcLevel") => Some(shim_KeAcquireInStackQueuedSpinLockAtDpcLevel as *const () as u64),
        ("ntoskrnl.exe", "KeCancelTimer") => Some(shim_KeCancelTimer as *const () as u64),
        ("ntoskrnl.exe", "KeReleaseInStackQueuedSpinLockFromDpcLevel") => Some(shim_KeReleaseInStackQueuedSpinLockFromDpcLevel as *const () as u64),
        ("ntoskrnl.exe", "KeQueryInterruptTimePrecise") => Some(shim_KeQueryInterruptTimePrecise as *const () as u64),
        ("ntoskrnl.exe", "ZwYieldExecution") => Some(shim_ZwYieldExecution as *const () as u64),
        ("ntoskrnl.exe", "ExAcquirePushLockExclusiveEx") => Some(shim_ExAcquirePushLockExclusiveEx as *const () as u64),
        ("ntoskrnl.exe", "ExTryAcquirePushLockExclusiveEx") => Some(shim_ExTryAcquirePushLockExclusiveEx as *const () as u64),
        ("ntoskrnl.exe", "KeEnterCriticalRegion") => Some(shim_KeEnterCriticalRegion as *const () as u64),
        ("ntoskrnl.exe", "KeLeaveCriticalRegion") => Some(shim_KeLeaveCriticalRegion as *const () as u64),
        ("ntoskrnl.exe", "ExReleasePushLockExclusiveEx") => Some(shim_ExReleasePushLockExclusiveEx as *const () as u64),
        ("ntoskrnl.exe", "ExQueryDepthSList") => Some(shim_ExQueryDepthSList as *const () as u64),
        ("ntoskrnl.exe", "ZwUpdateWnfStateData") => Some(shim_ZwUpdateWnfStateData as *const () as u64),
        ("ntoskrnl.exe", "ExFreePoolWithTag") => Some(crate::ntshim_impl::shim_ExFreePoolWithTag as *const () as u64),
        ("ntoskrnl.exe", "IoFreeWorkItem") => Some(crate::ntshim_impl::shim_IoFreeWorkItem as *const () as u64),
        ("ntoskrnl.exe", "ExAllocatePoolWithTag") => Some(crate::ntshim_impl::shim_ExAllocatePoolWithTag as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentProcessSessionId") => Some(shim_PsGetCurrentProcessSessionId as *const () as u64),
        ("ntoskrnl.exe", "KeReadStateEvent") => Some(shim_KeReadStateEvent as *const () as u64),
        ("ntoskrnl.exe", "PoFxSetComponentLatency") => Some(shim_PoFxSetComponentLatency as *const () as u64),
        ("ntoskrnl.exe", "ExQueueWorkItem") => Some(shim_ExQueueWorkItem as *const () as u64),
        ("ntoskrnl.exe", "PoFxSetComponentResidency") => Some(shim_PoFxSetComponentResidency as *const () as u64),
        ("ntoskrnl.exe", "ExReleasePushLockSharedEx") => Some(shim_ExReleasePushLockSharedEx as *const () as u64),
        ("ntoskrnl.exe", "ExAcquirePushLockSharedEx") => Some(shim_ExAcquirePushLockSharedEx as *const () as u64),
        ("ntoskrnl.exe", "ExTryAcquirePushLockSharedEx") => Some(shim_ExTryAcquirePushLockSharedEx as *const () as u64),
        ("ntoskrnl.exe", "ExIsResourceAcquiredExclusiveLite") => Some(shim_ExIsResourceAcquiredExclusiveLite as *const () as u64),
        ("ntoskrnl.exe", "ExIsResourceAcquiredSharedLite") => Some(shim_ExIsResourceAcquiredSharedLite as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentProcess") => Some(crate::ntshim_impl::shim_PsGetCurrentProcess as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireResourceSharedLite") => Some(shim_ExAcquireResourceSharedLite as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireResourceExclusiveLite") => Some(shim_ExAcquireResourceExclusiveLite as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseResourceLite") => Some(shim_ExReleaseResourceLite as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeSpinLock") => Some(crate::ntshim_impl::shim_KeInitializeSpinLock as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeEvent") => Some(crate::ntshim_impl::shim_KeInitializeEvent as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeTimer") => Some(shim_KeInitializeTimer as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeDpc") => Some(crate::ntshim_impl::shim_KeInitializeDpc as *const () as u64),
        ("ntoskrnl.exe", "ExDeleteResourceLite") => Some(shim_ExDeleteResourceLite as *const () as u64),
        ("ntoskrnl.exe", "RtlQueryRegistryValuesEx") => Some(shim_RtlQueryRegistryValuesEx as *const () as u64),
        ("ntoskrnl.exe", "PoFxRegisterDevice") => Some(crate::ntshim_impl::shim_PoFxRegisterDevice as *const () as u64),
        ("ntoskrnl.exe", "KeQueryTimeIncrement") => Some(shim_KeQueryTimeIncrement as *const () as u64),
        ("ntoskrnl.exe", "PoFxSetDeviceIdleTimeout") => Some(shim_PoFxSetDeviceIdleTimeout as *const () as u64),
        ("ntoskrnl.exe", "InitializeSListHead") => Some(shim_InitializeSListHead as *const () as u64),
        ("ntoskrnl.exe", "PsCreateSystemThread") => Some(crate::ntshim_impl::shim_PsCreateSystemThread as *const () as u64),
        ("ntoskrnl.exe", "PoFxUnregisterDevice") => Some(crate::ntshim_impl::shim_PoFxUnregisterDevice as *const () as u64),
        ("ntoskrnl.exe", "bsearch") => Some(shim_bsearch as *const () as u64),
        ("ntoskrnl.exe", "wcsrchr") => Some(shim_wcsrchr as *const () as u64),
        ("ntoskrnl.exe", "RtlCompareUnicodeStrings") => Some(shim_RtlCompareUnicodeStrings as *const () as u64),
        ("ntoskrnl.exe", "RtlFreeUnicodeString") => Some(crate::ntshim_impl::shim_RtlFreeUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "ExInitializeResourceLite") => Some(shim_ExInitializeResourceLite as *const () as u64),
        ("ntoskrnl.exe", "IoGetDeviceAttachmentBaseRef") => Some(shim_IoGetDeviceAttachmentBaseRef as *const () as u64),
        ("ntoskrnl.exe", "ObfDereferenceObject") => Some(crate::ntshim_impl::shim_ObfDereferenceObject as *const () as u64),
        ("ntoskrnl.exe", "ZwAllocateLocallyUniqueId") => Some(shim_ZwAllocateLocallyUniqueId as *const () as u64),
        ("ntoskrnl.exe", "RtlNotifyFeatureUsage") => Some(shim_RtlNotifyFeatureUsage as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryWnfStateData") => Some(shim_ZwQueryWnfStateData as *const () as u64),
        ("ntoskrnl.exe", "RtlQueryFeatureConfiguration") => Some(shim_RtlQueryFeatureConfiguration as *const () as u64),
        ("ntoskrnl.exe", "KeResetEvent") => Some(crate::ntshim_impl::shim_KeResetEvent as *const () as u64),
        ("ntoskrnl.exe", "KeDelayExecutionThread") => Some(crate::ntshim_impl::shim_KeDelayExecutionThread as *const () as u64),
        ("ntoskrnl.exe", "ObfReferenceObject") => Some(crate::ntshim_impl::shim_ObfReferenceObject as *const () as u64),
        ("ntoskrnl.exe", "KeFlushQueuedDpcs") => Some(shim_KeFlushQueuedDpcs as *const () as u64),
        ("ntoskrnl.exe", "ZwWaitForSingleObject") => Some(shim_ZwWaitForSingleObject as *const () as u64),
        ("ntoskrnl.exe", "ZwClose") => Some(shim_ZwClose as *const () as u64),
        ("ntoskrnl.exe", "PoUnregisterPowerSettingCallback") => Some(shim_PoUnregisterPowerSettingCallback as *const () as u64),
        ("ntoskrnl.exe", "IoBuildSynchronousFsdRequest") => Some(shim_IoBuildSynchronousFsdRequest as *const () as u64),
        ("ntoskrnl.exe", "IofCallDriver") => Some(crate::ntshim_impl::shim_IofCallDriver as *const () as u64),
        ("ntoskrnl.exe", "EtwActivityIdControl") => Some(shim_EtwActivityIdControl as *const () as u64),
        ("ntoskrnl.exe", "RtlInitAnsiString") => Some(crate::ntshim_impl::shim_RtlInitAnsiString as *const () as u64),
        ("ntoskrnl.exe", "RtlAnsiStringToUnicodeString") => Some(crate::ntshim_impl::shim_RtlAnsiStringToUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "RtlInitUnicodeString") => Some(crate::ntshim_impl::shim_RtlInitUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "MmGetPhysicalMemoryRanges") => Some(crate::ntshim_impl::shim_MmGetPhysicalMemoryRanges as *const () as u64),
        ("ntoskrnl.exe", "MmCreateSection") => Some(shim_MmCreateSection as *const () as u64),
        ("ntoskrnl.exe", "MmMapViewInSystemSpace") => Some(shim_MmMapViewInSystemSpace as *const () as u64),
        ("ntoskrnl.exe", "IoAllocateMdl") => Some(shim_IoAllocateMdl as *const () as u64),
        ("ntoskrnl.exe", "MmProbeAndLockPages") => Some(crate::ntshim_impl::shim_MmProbeAndLockPages as *const () as u64),
        ("ntoskrnl.exe", "MmUnlockPages") => Some(crate::ntshim_impl::shim_MmUnlockPages as *const () as u64),
        ("ntoskrnl.exe", "IoFreeMdl") => Some(shim_IoFreeMdl as *const () as u64),
        ("ntoskrnl.exe", "MmUnmapViewInSystemSpace") => Some(shim_MmUnmapViewInSystemSpace as *const () as u64),
        ("ntoskrnl.exe", "MmMapViewInSystemSpaceEx") => Some(shim_MmMapViewInSystemSpaceEx as *const () as u64),
        ("ntoskrnl.exe", "SeExports") => Some(shim_SeExports as *const () as u64),
        ("ntoskrnl.exe", "RtlCheckTokenMembership") => Some(shim_RtlCheckTokenMembership as *const () as u64),
        ("ntoskrnl.exe", "KeQueryUnbiasedInterruptTime") => Some(shim_KeQueryUnbiasedInterruptTime as *const () as u64),
        ("ntoskrnl.exe", "ZwOpenKey") => Some(shim_ZwOpenKey as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryKey") => Some(shim_ZwQueryKey as *const () as u64),
        ("ntoskrnl.exe", "ZwDeleteKey") => Some(shim_ZwDeleteKey as *const () as u64),
        ("ntoskrnl.exe", "KeUnstackDetachProcess") => Some(shim_KeUnstackDetachProcess as *const () as u64),
        ("ntoskrnl.exe", "KeStackAttachProcess") => Some(shim_KeStackAttachProcess as *const () as u64),
        ("ntoskrnl.exe", "IoSizeofWorkItem") => Some(shim_IoSizeofWorkItem as *const () as u64),
        ("ntoskrnl.exe", "IoInitializeWorkItem") => Some(shim_IoInitializeWorkItem as *const () as u64),
        ("ntoskrnl.exe", "DbgPrintEx") => Some(crate::ntshim_impl::shim_DbgPrintEx as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessSessionId") => Some(shim_PsGetProcessSessionId as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeTimerEx") => Some(shim_KeInitializeTimerEx as *const () as u64),
        ("ntoskrnl.exe", "IoCreateNotificationEvent") => Some(shim_IoCreateNotificationEvent as *const () as u64),
        ("ntoskrnl.exe", "KeClearEvent") => Some(crate::ntshim_impl::shim_KeClearEvent as *const () as u64),
        ("ntoskrnl.exe", "ZwCreateEvent") => Some(shim_ZwCreateEvent as *const () as u64),
        ("ntoskrnl.exe", "ObReferenceObjectByHandle") => Some(crate::ntshim_impl::shim_ObReferenceObjectByHandle as *const () as u64),
        ("ntoskrnl.exe", "ExEventObjectType") => Some(shim_ExEventObjectType as *const () as u64),
        ("ntoskrnl.exe", "ExUuidCreate") => Some(shim_ExUuidCreate as *const () as u64),
        ("ntoskrnl.exe", "KeSetTimerEx") => Some(shim_KeSetTimerEx as *const () as u64),
        ("ntoskrnl.exe", "KeWaitForMultipleObjects") => Some(shim_KeWaitForMultipleObjects as *const () as u64),
        ("ntoskrnl.exe", "qsort") => Some(shim_qsort as *const () as u64),
        ("ntoskrnl.exe", "ExDeleteLookasideListEx") => Some(shim_ExDeleteLookasideListEx as *const () as u64),
        ("ntoskrnl.exe", "ExInitializeRundownProtection") => Some(shim_ExInitializeRundownProtection as *const () as u64),
        ("ntoskrnl.exe", "ExInitializeLookasideListEx") => Some(shim_ExInitializeLookasideListEx as *const () as u64),
        ("ntoskrnl.exe", "ExAllocatePoolWithQuotaTag") => Some(crate::ntshim_impl::shim_ExAllocatePoolWithQuotaTag as *const () as u64),
        ("ntoskrnl.exe", "ExWaitForRundownProtectionRelease") => Some(shim_ExWaitForRundownProtectionRelease as *const () as u64),
        ("ntoskrnl.exe", "ExReInitializeRundownProtection") => Some(shim_ExReInitializeRundownProtection as *const () as u64),
        ("ntoskrnl.exe", "wcsnlen") => Some(shim_wcsnlen as *const () as u64),
        ("ntoskrnl.exe", "RtlAppendUnicodeToString") => Some(shim_RtlAppendUnicodeToString as *const () as u64),
        ("ntoskrnl.exe", "ObOpenObjectByPointer") => Some(shim_ObOpenObjectByPointer as *const () as u64),
        ("ntoskrnl.exe", "ObGetObjectType") => Some(shim_ObGetObjectType as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseRundownProtection") => Some(shim_ExReleaseRundownProtection as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireRundownProtection") => Some(shim_ExAcquireRundownProtection as *const () as u64),
        ("ntoskrnl.exe", "ExDeletePagedLookasideList") => Some(shim_ExDeletePagedLookasideList as *const () as u64),
        ("ntoskrnl.exe", "ExInitializePagedLookasideList") => Some(shim_ExInitializePagedLookasideList as *const () as u64),
        ("ntoskrnl.exe", "PoFxCompleteDirectedPowerDown") => Some(shim_PoFxCompleteDirectedPowerDown as *const () as u64),
        ("ntoskrnl.exe", "PoNotifyVSyncChange") => Some(shim_PoNotifyVSyncChange as *const () as u64),
        ("ntoskrnl.exe", "PoFxCompleteIdleCondition") => Some(shim_PoFxCompleteIdleCondition as *const () as u64),
        ("ntoskrnl.exe", "PoFxCompleteDevicePowerNotRequired") => Some(shim_PoFxCompleteDevicePowerNotRequired as *const () as u64),
        ("ntoskrnl.exe", "MmUserProbeAddress") => Some(shim_MmUserProbeAddress as *const () as u64),
        ("ntoskrnl.exe", "ExRaiseDatatypeMisalignment") => Some(shim_ExRaiseDatatypeMisalignment as *const () as u64),
        ("ntoskrnl.exe", "IoGetDeviceObjectPointer") => Some(crate::ntshim_impl::shim_IoGetDeviceObjectPointer as *const () as u64),
        ("ntoskrnl.exe", "ExGetPreviousMode") => Some(shim_ExGetPreviousMode as *const () as u64),
        ("ntoskrnl.exe", "RtlGetNtSystemRoot") => Some(shim_RtlGetNtSystemRoot as *const () as u64),
        ("ntoskrnl.exe", "_wcslwr") => Some(shim__wcslwr as *const () as u64),
        ("ntoskrnl.exe", "wcsstr") => Some(shim_wcsstr as *const () as u64),
        ("ntoskrnl.exe", "PsAttachSiloToCurrentThread") => Some(shim_PsAttachSiloToCurrentThread as *const () as u64),
        ("ntoskrnl.exe", "PsGetHostSilo") => Some(shim_PsGetHostSilo as *const () as u64),
        ("ntoskrnl.exe", "wcsncmp") => Some(shim_wcsncmp as *const () as u64),
        ("ntoskrnl.exe", "SeCaptureSubjectContext") => Some(shim_SeCaptureSubjectContext as *const () as u64),
        ("ntoskrnl.exe", "RtlCreateSecurityDescriptor") => Some(shim_RtlCreateSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlLengthRequiredSid") => Some(crate::ntshim_impl::shim_RtlLengthRequiredSid as *const () as u64),
        ("ntoskrnl.exe", "RtlInitializeSid") => Some(crate::ntshim_impl::shim_RtlInitializeSid as *const () as u64),
        ("ntoskrnl.exe", "RtlSubAuthoritySid") => Some(crate::ntshim_impl::shim_RtlSubAuthoritySid as *const () as u64),
        ("ntoskrnl.exe", "RtlLengthSid") => Some(shim_RtlLengthSid as *const () as u64),
        ("ntoskrnl.exe", "RtlCreateAcl") => Some(shim_RtlCreateAcl as *const () as u64),
        ("ntoskrnl.exe", "RtlAddAccessAllowedAce") => Some(shim_RtlAddAccessAllowedAce as *const () as u64),
        ("ntoskrnl.exe", "RtlSetDaclSecurityDescriptor") => Some(shim_RtlSetDaclSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "SeAccessCheck") => Some(shim_SeAccessCheck as *const () as u64),
        ("ntoskrnl.exe", "SeReleaseSubjectContext") => Some(shim_SeReleaseSubjectContext as *const () as u64),
        ("ntoskrnl.exe", "ZwOpenThreadTokenEx") => Some(shim_ZwOpenThreadTokenEx as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryInformationToken") => Some(shim_ZwQueryInformationToken as *const () as u64),
        ("ntoskrnl.exe", "ZwOpenProcessTokenEx") => Some(shim_ZwOpenProcessTokenEx as *const () as u64),
        ("ntoskrnl.exe", "RtlSubAuthorityCountSid") => Some(shim_RtlSubAuthorityCountSid as *const () as u64),
        ("ntoskrnl.exe", "RtlEqualSid") => Some(shim_RtlEqualSid as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentThreadPreviousMode") => Some(shim_PsGetCurrentThreadPreviousMode as *const () as u64),
        ("ntoskrnl.exe", "KdRefreshDebuggerNotPresent") => Some(shim_KdRefreshDebuggerNotPresent as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessImageFileName") => Some(crate::ntshim_impl::shim_PsGetProcessImageFileName as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentThreadId") => Some(crate::ntshim_impl::shim_PsGetCurrentThreadId as *const () as u64),
        ("ntoskrnl.exe", "MmRotatePhysicalView") => Some(shim_MmRotatePhysicalView as *const () as u64),
        ("ntoskrnl.exe", "MmFreePagesFromMdl") => Some(shim_MmFreePagesFromMdl as *const () as u64),
        ("ntoskrnl.exe", "ZwFreeVirtualMemory") => Some(shim_ZwFreeVirtualMemory as *const () as u64),
        ("ntoskrnl.exe", "PsIsProtectedProcess") => Some(shim_PsIsProtectedProcess as *const () as u64),
        ("ntoskrnl.exe", "PsIsProtectedProcessLight") => Some(shim_PsIsProtectedProcessLight as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryVirtualMemory") => Some(shim_ZwQueryVirtualMemory as *const () as u64),
        ("ntoskrnl.exe", "ZwQuerySection") => Some(shim_ZwQuerySection as *const () as u64),
        ("ntoskrnl.exe", "ObCloseHandle") => Some(shim_ObCloseHandle as *const () as u64),
        ("ntoskrnl.exe", "MmSectionObjectType") => Some(shim_MmSectionObjectType as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentProcessId") => Some(crate::ntshim_impl::shim_PsGetCurrentProcessId as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessId") => Some(crate::ntshim_impl::shim_PsGetProcessId as *const () as u64),
        ("ntoskrnl.exe", "KeReleaseSemaphore") => Some(crate::ntshim_impl::shim_KeReleaseSemaphore as *const () as u64),
        ("ntoskrnl.exe", "PsIsThreadTerminating") => Some(shim_PsIsThreadTerminating as *const () as u64),
        ("ntoskrnl.exe", "PsTerminateSystemThread") => Some(crate::ntshim_impl::shim_PsTerminateSystemThread as *const () as u64),
        ("ntoskrnl.exe", "ExSubscribeWnfStateChange") => Some(shim_ExSubscribeWnfStateChange as *const () as u64),
        ("ntoskrnl.exe", "ExUnsubscribeWnfStateChange") => Some(shim_ExUnsubscribeWnfStateChange as *const () as u64),
        ("ntoskrnl.exe", "InbvNotifyDisplayOwnershipChange") => Some(shim_InbvNotifyDisplayOwnershipChange as *const () as u64),
        ("ntoskrnl.exe", "ZwOpenFile") => Some(crate::ntshim_impl::shim_ZwOpenFile as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryInformationFile") => Some(shim_ZwQueryInformationFile as *const () as u64),
        ("ntoskrnl.exe", "ZwReadFile") => Some(shim_ZwReadFile as *const () as u64),
        ("ntoskrnl.exe", "KeAcquireSpinLockRaiseToDpc") => Some(crate::ntshim_impl::shim_KeAcquireSpinLockRaiseToDpc as *const () as u64),
        ("ntoskrnl.exe", "KeReleaseSpinLock") => Some(crate::ntshim_impl::shim_KeReleaseSpinLock as *const () as u64),
        ("ntoskrnl.exe", "MmUnsecureVirtualMemory") => Some(shim_MmUnsecureVirtualMemory as *const () as u64),
        ("ntoskrnl.exe", "ZwAllocateVirtualMemory") => Some(shim_ZwAllocateVirtualMemory as *const () as u64),
        ("ntoskrnl.exe", "MmSecureVirtualMemory") => Some(shim_MmSecureVirtualMemory as *const () as u64),
        ("ntoskrnl.exe", "vswprintf_s") => Some(shim_vswprintf_s as *const () as u64),
        ("ntoskrnl.exe", "RtlCopyLuid") => Some(shim_RtlCopyLuid as *const () as u64),
        ("ntoskrnl.exe", "_purecall") => Some(crate::ntshim_impl::shim__purecall as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessDxgProcess") => Some(shim_PsGetProcessDxgProcess as *const () as u64),
        ("ntoskrnl.exe", "MmMapLockedPagesSpecifyCache") => Some(crate::ntshim_impl::shim_MmMapLockedPagesSpecifyCache as *const () as u64),
        ("ntoskrnl.exe", "PoFxActivateComponent") => Some(shim_PoFxActivateComponent as *const () as u64),
        ("ntoskrnl.exe", "ZwEnumerateValueKey") => Some(shim_ZwEnumerateValueKey as *const () as u64),
        ("ntoskrnl.exe", "MmAllocatePagesForMdlEx") => Some(shim_MmAllocatePagesForMdlEx as *const () as u64),
        ("ntoskrnl.exe", "MmMapViewOfSection") => Some(shim_MmMapViewOfSection as *const () as u64),
        ("ntoskrnl.exe", "MmUnmapViewOfSection") => Some(shim_MmUnmapViewOfSection as *const () as u64),
        ("ntoskrnl.exe", "MmUnmapLockedPages") => Some(shim_MmUnmapLockedPages as *const () as u64),
        ("ntoskrnl.exe", "RtlCopyUnicodeString") => Some(crate::ntshim_impl::shim_RtlCopyUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "ZwSetValueKey") => Some(shim_ZwSetValueKey as *const () as u64),
        ("ntoskrnl.exe", "IoQueueWorkItem") => Some(crate::ntshim_impl::shim_IoQueueWorkItem as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessWow64Process") => Some(shim_PsGetProcessWow64Process as *const () as u64),
        ("ntoskrnl.exe", "PsLookupProcessByProcessId") => Some(shim_PsLookupProcessByProcessId as *const () as u64),
        ("ntoskrnl.exe", "KePulseEvent") => Some(shim_KePulseEvent as *const () as u64),
        ("ntoskrnl.exe", "ZwOpenProcess") => Some(shim_ZwOpenProcess as *const () as u64),
        ("ntoskrnl.exe", "RtlCompareMemory") => Some(crate::ntshim_impl::shim_RtlCompareMemory as *const () as u64),
        ("ntoskrnl.exe", "ObCreateObject") => Some(crate::ntshim_impl::shim_ObCreateObject as *const () as u64),
        ("ntoskrnl.exe", "PsProcessType") => Some(shim_PsProcessType as *const () as u64),
        ("ntoskrnl.exe", "ObInsertObject") => Some(shim_ObInsertObject as *const () as u64),
        ("ntoskrnl.exe", "KdDebuggerEnabled") => Some(shim_KdDebuggerEnabled as *const () as u64),
        ("ntoskrnl.exe", "ExAllocatePool2") => Some(crate::ntshim_impl::shim_ExAllocatePool2 as *const () as u64),
        ("ntoskrnl.exe", "PoFxPowerControl") => Some(shim_PoFxPowerControl as *const () as u64),
        ("ntoskrnl.exe", "MmAllocateContiguousMemorySpecifyCache") => Some(crate::ntshim_impl::shim_MmAllocateContiguousMemorySpecifyCache as *const () as u64),
        ("ntoskrnl.exe", "MmFreeContiguousMemory") => Some(crate::ntshim_impl::shim_MmFreeContiguousMemory as *const () as u64),
        ("ntoskrnl.exe", "KiBugCheckData") => Some(shim_KiBugCheckData as *const () as u64),
        ("ntoskrnl.exe", "KeRegisterBugCheckReasonCallback") => Some(shim_KeRegisterBugCheckReasonCallback as *const () as u64),
        ("ntoskrnl.exe", "KeDeregisterBugCheckReasonCallback") => Some(shim_KeDeregisterBugCheckReasonCallback as *const () as u64),
        ("ntoskrnl.exe", "SeSinglePrivilegeCheck") => Some(crate::ntshim_impl::shim_SeSinglePrivilegeCheck as *const () as u64),
        ("ntoskrnl.exe", "ZwAlpcQueryInformation") => Some(shim_ZwAlpcQueryInformation as *const () as u64),
        ("ntoskrnl.exe", "ZwAlpcDisconnectPort") => Some(shim_ZwAlpcDisconnectPort as *const () as u64),
        ("ntoskrnl.exe", "_vsnwprintf") => Some(shim__vsnwprintf as *const () as u64),
        ("ntoskrnl.exe", "ZwAlpcConnectPort") => Some(shim_ZwAlpcConnectPort as *const () as u64),
        ("ntoskrnl.exe", "ZwAlpcSendWaitReceivePort") => Some(shim_ZwAlpcSendWaitReceivePort as *const () as u64),
        ("ntoskrnl.exe", "KeQueryRuntimeThread") => Some(shim_KeQueryRuntimeThread as *const () as u64),
        ("ntoskrnl.exe", "KfRaiseIrql") => Some(shim_KfRaiseIrql as *const () as u64),
        ("ntoskrnl.exe", "KeLowerIrql") => Some(crate::ntshim_impl::shim_KeLowerIrql as *const () as u64),
        ("ntoskrnl.exe", "IoGetAttachedDeviceReference") => Some(crate::ntshim_impl::shim_IoGetAttachedDeviceReference as *const () as u64),
        ("ntoskrnl.exe", "IoBuildDeviceIoControlRequest") => Some(crate::ntshim_impl::shim_IoBuildDeviceIoControlRequest as *const () as u64),
        ("ntoskrnl.exe", "PsSetThreadProperty") => Some(shim_PsSetThreadProperty as *const () as u64),
        ("ntoskrnl.exe", "ExQueryWnfStateData") => Some(shim_ExQueryWnfStateData as *const () as u64),
        ("ntoskrnl.exe", "RtlRegisterFeatureConfigurationChangeNotification") => Some(shim_RtlRegisterFeatureConfigurationChangeNotification as *const () as u64),
        ("ntoskrnl.exe", "RtlQueryFeatureConfigurationChangeStamp") => Some(shim_RtlQueryFeatureConfigurationChangeStamp as *const () as u64),
        ("ntoskrnl.exe", "PsSetCreateProcessNotifyRoutineEx") => Some(shim_PsSetCreateProcessNotifyRoutineEx as *const () as u64),
        ("ntoskrnl.exe", "ZwQuerySystemInformation") => Some(shim_ZwQuerySystemInformation as *const () as u64),
        ("ntoskrnl.exe", "RtlGetSuiteMask") => Some(shim_RtlGetSuiteMask as *const () as u64),
        ("ntoskrnl.exe", "RtlUnregisterFeatureConfigurationChangeNotification") => Some(shim_RtlUnregisterFeatureConfigurationChangeNotification as *const () as u64),
        ("ntoskrnl.exe", "IoRegisterShutdownNotification") => Some(shim_IoRegisterShutdownNotification as *const () as u64),
        ("ntoskrnl.exe", "IoUnregisterShutdownNotification") => Some(shim_IoUnregisterShutdownNotification as *const () as u64),
        ("ntoskrnl.exe", "IoDeleteDevice") => Some(crate::ntshim_impl::shim_IoDeleteDevice as *const () as u64),
        ("ntoskrnl.exe", "IofCompleteRequest") => Some(shim_IofCompleteRequest as *const () as u64),
        ("ntoskrnl.exe", "ProbeForWrite") => Some(shim_ProbeForWrite as *const () as u64),
        ("ntoskrnl.exe", "EtwRegister") => Some(crate::ntshim_impl::shim_EtwRegister as *const () as u64),
        ("ntoskrnl.exe", "EtwUnregister") => Some(crate::ntshim_impl::shim_EtwUnregister as *const () as u64),
        ("ntoskrnl.exe", "ZwCreateFile") => Some(crate::ntshim_impl::shim_ZwCreateFile as *const () as u64),
        ("ntoskrnl.exe", "ZwDeleteFile") => Some(shim_ZwDeleteFile as *const () as u64),
        ("ntoskrnl.exe", "ZwCreateSection") => Some(shim_ZwCreateSection as *const () as u64),
        ("ntoskrnl.exe", "PsInitialSystemProcess") => Some(shim_PsInitialSystemProcess as *const () as u64),
        ("ntoskrnl.exe", "LdrResFindResource") => Some(shim_LdrResFindResource as *const () as u64),
        ("ntoskrnl.exe", "ZwSetInformationFile") => Some(shim_ZwSetInformationFile as *const () as u64),
        ("ntoskrnl.exe", "ZwWriteFile") => Some(shim_ZwWriteFile as *const () as u64),
        ("ntoskrnl.exe", "_wcsnicmp") => Some(crate::ntshim_impl::shim__wcsnicmp as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryDirectoryFile") => Some(shim_ZwQueryDirectoryFile as *const () as u64),
        ("ntoskrnl.exe", "ZwEnumerateKey") => Some(shim_ZwEnumerateKey as *const () as u64),
        ("ntoskrnl.exe", "RtlGetNtProductType") => Some(shim_RtlGetNtProductType as *const () as u64),
        ("ntoskrnl.exe", "RtlGetActiveConsoleId") => Some(shim_RtlGetActiveConsoleId as *const () as u64),
        ("ntoskrnl.exe", "KeAreAllApcsDisabled") => Some(shim_KeAreAllApcsDisabled as *const () as u64),
        ("ntoskrnl.exe", "KeBugCheckEx") => Some(crate::ntshim_impl::shim_KeBugCheckEx as *const () as u64),
        ("ntoskrnl.exe", "ExSystemTimeToLocalTime") => Some(shim_ExSystemTimeToLocalTime as *const () as u64),
        ("ntoskrnl.exe", "RtlNumberOfClearBits") => Some(shim_RtlNumberOfClearBits as *const () as u64),
        ("ntoskrnl.exe", "RtlInitializeBitMap") => Some(shim_RtlInitializeBitMap as *const () as u64),
        ("ntoskrnl.exe", "ZwPowerInformation") => Some(shim_ZwPowerInformation as *const () as u64),
        ("ntoskrnl.exe", "ZwCreateKey") => Some(shim_ZwCreateKey as *const () as u64),
        ("ntoskrnl.exe", "RtlFindClearBitsAndSet") => Some(shim_RtlFindClearBitsAndSet as *const () as u64),
        ("ntoskrnl.exe", "RtlClearBits") => Some(shim_RtlClearBits as *const () as u64),
        ("ntoskrnl.exe", "PsGetServerSiloServiceSessionId") => Some(shim_PsGetServerSiloServiceSessionId as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentServerSilo") => Some(shim_PsGetCurrentServerSilo as *const () as u64),
        ("ntoskrnl.exe", "IoGetDeviceInterfaces") => Some(shim_IoGetDeviceInterfaces as *const () as u64),
        ("ntoskrnl.exe", "RtlWriteRegistryValue") => Some(shim_RtlWriteRegistryValue as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryValueKey") => Some(shim_ZwQueryValueKey as *const () as u64),
        ("ntoskrnl.exe", "ZwSetSystemInformation") => Some(shim_ZwSetSystemInformation as *const () as u64),
        ("ntoskrnl.exe", "strncmp") => Some(crate::ntshim_impl::shim_strncmp as *const () as u64),
        ("ntoskrnl.exe", "ObOpenObjectByName") => Some(shim_ObOpenObjectByName as *const () as u64),
        ("ntoskrnl.exe", "ObCreateObjectType") => Some(shim_ObCreateObjectType as *const () as u64),
        ("ntoskrnl.exe", "ObIsKernelHandle") => Some(shim_ObIsKernelHandle as *const () as u64),
        ("ntoskrnl.exe", "RtlMapGenericMask") => Some(shim_RtlMapGenericMask as *const () as u64),
        ("ntoskrnl.exe", "ObDuplicateObject") => Some(shim_ObDuplicateObject as *const () as u64),
        ("ntoskrnl.exe", "ExSemaphoreObjectType") => Some(shim_ExSemaphoreObjectType as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeSemaphore") => Some(crate::ntshim_impl::shim_KeInitializeSemaphore as *const () as u64),
        ("ntoskrnl.exe", "ObDeleteCapturedInsertInfo") => Some(shim_ObDeleteCapturedInsertInfo as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessExitProcessCalled") => Some(shim_PsGetProcessExitProcessCalled as *const () as u64),
        ("ntoskrnl.exe", "PsSetProcessDxgProcess") => Some(shim_PsSetProcessDxgProcess as *const () as u64),
        ("ntoskrnl.exe", "PsIsHostSilo") => Some(shim_PsIsHostSilo as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessServerSilo") => Some(shim_PsGetProcessServerSilo as *const () as u64),
        ("ntoskrnl.exe", "PsGetThreadProperty") => Some(shim_PsGetThreadProperty as *const () as u64),
        ("ntoskrnl.exe", "PsGetThreadSessionId") => Some(shim_PsGetThreadSessionId as *const () as u64),
        ("ntoskrnl.exe", "PsGetThreadWin32Thread") => Some(shim_PsGetThreadWin32Thread as *const () as u64),
        ("ntoskrnl.exe", "PsGetCurrentThreadProcess") => Some(shim_PsGetCurrentThreadProcess as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessSessionIdEx") => Some(shim_PsGetProcessSessionIdEx as *const () as u64),
        ("ntoskrnl.exe", "KeIsAttachedProcess") => Some(shim_KeIsAttachedProcess as *const () as u64),
        ("ntoskrnl.exe", "PsReferencePrimaryToken") => Some(shim_PsReferencePrimaryToken as *const () as u64),
        ("ntoskrnl.exe", "SeQueryInformationToken") => Some(shim_SeQueryInformationToken as *const () as u64),
        ("ntoskrnl.exe", "SeSecurityAttributePresent") => Some(shim_SeSecurityAttributePresent as *const () as u64),
        ("ntoskrnl.exe", "PsDereferencePrimaryToken") => Some(shim_PsDereferencePrimaryToken as *const () as u64),
        ("ntoskrnl.exe", "RtlCapabilityCheck") => Some(shim_RtlCapabilityCheck as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryInformationProcess") => Some(shim_ZwQueryInformationProcess as *const () as u64),
        ("ntoskrnl.exe", "PsGetProcessExitStatus") => Some(shim_PsGetProcessExitStatus as *const () as u64),
        ("ntoskrnl.exe", "RtlCompareUnicodeString") => Some(crate::ntshim_impl::shim_RtlCompareUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "RtlIsMultiSessionSku") => Some(shim_RtlIsMultiSessionSku as *const () as u64),
        ("ntoskrnl.exe", "ZwQueryLicenseValue") => Some(shim_ZwQueryLicenseValue as *const () as u64),
        ("ntoskrnl.exe", "RtlGetProductInfo") => Some(shim_RtlGetProductInfo as *const () as u64),
        ("ntoskrnl.exe", "IoInvalidateDeviceRelations") => Some(shim_IoInvalidateDeviceRelations as *const () as u64),
        ("ntoskrnl.exe", "wcsncpy_s") => Some(shim_wcsncpy_s as *const () as u64),
        ("ntoskrnl.exe", "PsDetachSiloFromCurrentThread") => Some(shim_PsDetachSiloFromCurrentThread as *const () as u64),
        ("ntoskrnl.exe", "TtmNotifyDeviceArrival") => Some(shim_TtmNotifyDeviceArrival as *const () as u64),
        ("ntoskrnl.exe", "TtmNotifyDeviceDeparture") => Some(shim_TtmNotifyDeviceDeparture as *const () as u64),
        ("ntoskrnl.exe", "RtlFormatCurrentUserKeyPath") => Some(shim_RtlFormatCurrentUserKeyPath as *const () as u64),
        ("ntoskrnl.exe", "ObReferenceObjectByPointer") => Some(crate::ntshim_impl::shim_ObReferenceObjectByPointer as *const () as u64),
        ("ntoskrnl.exe", "ObfDereferenceObjectWithTag") => Some(shim_ObfDereferenceObjectWithTag as *const () as u64),
        ("ntoskrnl.exe", "EtwSetInformation") => Some(shim_EtwSetInformation as *const () as u64),
        ("ntoskrnl.exe", "RtlEqualUnicodeString") => Some(crate::ntshim_impl::shim_RtlEqualUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "ZwTerminateProcess") => Some(shim_ZwTerminateProcess as *const () as u64),
        ("ntoskrnl.exe", "PsGetThreadProcess") => Some(shim_PsGetThreadProcess as *const () as u64),
        ("ntoskrnl.exe", "ObReferenceObjectByHandleWithTag") => Some(shim_ObReferenceObjectByHandleWithTag as *const () as u64),
        ("ntoskrnl.exe", "LpcPortObjectType") => Some(shim_LpcPortObjectType as *const () as u64),
        ("ntoskrnl.exe", "ObGetObjectSecurity") => Some(shim_ObGetObjectSecurity as *const () as u64),
        ("ntoskrnl.exe", "RtlGetDaclSecurityDescriptor") => Some(shim_RtlGetDaclSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlGetOwnerSecurityDescriptor") => Some(shim_RtlGetOwnerSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlGetGroupSecurityDescriptor") => Some(shim_RtlGetGroupSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlGetAce") => Some(shim_RtlGetAce as *const () as u64),
        ("ntoskrnl.exe", "RtlCopySid") => Some(shim_RtlCopySid as *const () as u64),
        ("ntoskrnl.exe", "RtlSetOwnerSecurityDescriptor") => Some(shim_RtlSetOwnerSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlSetGroupSecurityDescriptor") => Some(shim_RtlSetGroupSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlAddAce") => Some(shim_RtlAddAce as *const () as u64),
        ("ntoskrnl.exe", "ObReleaseObjectSecurity") => Some(shim_ObReleaseObjectSecurity as *const () as u64),
        ("ntoskrnl.exe", "RtlCaptureStackBackTrace") => Some(shim_RtlCaptureStackBackTrace as *const () as u64),
        ("ntoskrnl.exe", "RtlInt64ToUnicodeString") => Some(shim_RtlInt64ToUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "EtwWrite") => Some(crate::ntshim_impl::shim_EtwWrite as *const () as u64),
        ("ntoskrnl.exe", "sqrt") => Some(crate::ntshim_impl::shim_sqrt as *const () as u64),
        ("ntoskrnl.exe", "PoFxIdleComponent") => Some(shim_PoFxIdleComponent as *const () as u64),
        ("ntoskrnl.exe", "PoFxReportDevicePoweredOn") => Some(shim_PoFxReportDevicePoweredOn as *const () as u64),
        ("ntoskrnl.exe", "IoQueueWorkItemEx") => Some(shim_IoQueueWorkItemEx as *const () as u64),
        ("ntoskrnl.exe", "MmGetSystemRoutineAddress") => Some(crate::ntshim_impl::shim_MmGetSystemRoutineAddress as *const () as u64),
        ("ntoskrnl.exe", "IoCreateDevice") => Some(crate::ntshim_impl::shim_IoCreateDevice as *const () as u64),
        ("ntoskrnl.exe", "IoCreateDeviceSecure") => Some(crate::ntshim_impl::shim_IoCreateDeviceSecure as *const () as u64),
        ("ntoskrnl.exe", "IoDeviceObjectType") => Some(shim_IoDeviceObjectType as *const () as u64),
        ("ntoskrnl.exe", "ZwSetSecurityObject") => Some(shim_ZwSetSecurityObject as *const () as u64),
        ("ntoskrnl.exe", "IoIsWdmVersionAvailable") => Some(shim_IoIsWdmVersionAvailable as *const () as u64),
        ("ntoskrnl.exe", "RtlAbsoluteToSelfRelativeSD") => Some(shim_RtlAbsoluteToSelfRelativeSD as *const () as u64),
        ("ntoskrnl.exe", "wcschr") => Some(shim_wcschr as *const () as u64),
        ("ntoskrnl.exe", "RtlLengthSecurityDescriptor") => Some(shim_RtlLengthSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "_snwprintf") => Some(shim__snwprintf as *const () as u64),
        ("ntoskrnl.exe", "SeCaptureSecurityDescriptor") => Some(shim_SeCaptureSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "RtlGetSaclSecurityDescriptor") => Some(shim_RtlGetSaclSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "__chkstk") => Some(crate::ntshim_impl::shim___chkstk as *const () as u64),
        ("ntoskrnl.exe", "IoAllocateWorkItem") => Some(crate::ntshim_impl::shim_IoAllocateWorkItem as *const () as u64),
        ("ntoskrnl.exe", "PoFxCompleteIdleState") => Some(shim_PoFxCompleteIdleState as *const () as u64),
        ("ntoskrnl.exe", "ExpInterlockedPushEntrySList") => Some(shim_ExpInterlockedPushEntrySList as *const () as u64),
        ("ntoskrnl.exe", "ExInterlockedRemoveHeadList") => Some(shim_ExInterlockedRemoveHeadList as *const () as u64),
        ("ntoskrnl.exe", "KeSetEvent") => Some(crate::ntshim_impl::shim_KeSetEvent as *const () as u64),
        ("ntoskrnl.exe", "ExInterlockedInsertTailList") => Some(shim_ExInterlockedInsertTailList as *const () as u64),
        ("ntoskrnl.exe", "KeWaitForSingleObject") => Some(crate::ntshim_impl::shim_KeWaitForSingleObject as *const () as u64),
        ("ntoskrnl.exe", "ExpInterlockedPopEntrySList") => Some(shim_ExpInterlockedPopEntrySList as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireFastMutex") => Some(shim_ExAcquireFastMutex as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseFastMutex") => Some(shim_ExReleaseFastMutex as *const () as u64),
        ("ntoskrnl.exe", "DbgkWerCaptureLiveKernelDump") => Some(shim_DbgkWerCaptureLiveKernelDump as *const () as u64),
        ("ntoskrnl.exe", "ExSystemExceptionFilter") => Some(shim_ExSystemExceptionFilter as *const () as u64),
        ("ntoskrnl.exe", "RtlEnumerateGenericTableWithoutSplaying") => Some(shim_RtlEnumerateGenericTableWithoutSplaying as *const () as u64),
        ("ntoskrnl.exe", "ZwClearEvent") => Some(shim_ZwClearEvent as *const () as u64),
        ("ntoskrnl.exe", "ZwSetEvent") => Some(shim_ZwSetEvent as *const () as u64),
        ("ntoskrnl.exe", "RtlDeleteElementGenericTable") => Some(shim_RtlDeleteElementGenericTable as *const () as u64),
        ("ntoskrnl.exe", "RtlInsertElementGenericTable") => Some(shim_RtlInsertElementGenericTable as *const () as u64),
        ("ntoskrnl.exe", "RtlGetElementGenericTable") => Some(shim_RtlGetElementGenericTable as *const () as u64),
        ("ntoskrnl.exe", "RtlNumberGenericTableElements") => Some(shim_RtlNumberGenericTableElements as *const () as u64),
        ("ntoskrnl.exe", "MmMapViewInSessionSpace") => Some(shim_MmMapViewInSessionSpace as *const () as u64),
        ("ntoskrnl.exe", "MmUnmapViewInSessionSpace") => Some(shim_MmUnmapViewInSessionSpace as *const () as u64),
        ("ntoskrnl.exe", "RtlInitializeGenericTable") => Some(shim_RtlInitializeGenericTable as *const () as u64),
        ("ntoskrnl.exe", "ZwWaitForMultipleObjects") => Some(shim_ZwWaitForMultipleObjects as *const () as u64),
        ("ntoskrnl.exe", "NtClose") => Some(shim_NtClose as *const () as u64),
        ("ntoskrnl.exe", "EtwpReenableStackWalkApc") => Some(shim_EtwpReenableStackWalkApc as *const () as u64),
        ("ntoskrnl.exe", "EtwpDisableStackWalkApc") => Some(shim_EtwpDisableStackWalkApc as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireSpinLockExclusive") => Some(shim_ExAcquireSpinLockExclusive as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireSpinLockSharedAtDpcLevel") => Some(shim_ExAcquireSpinLockSharedAtDpcLevel as *const () as u64),
        ("ntoskrnl.exe", "ExAcquireSpinLockShared") => Some(shim_ExAcquireSpinLockShared as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseSpinLockShared") => Some(shim_ExReleaseSpinLockShared as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseSpinLockSharedFromDpcLevel") => Some(shim_ExReleaseSpinLockSharedFromDpcLevel as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseSpinLockExclusive") => Some(shim_ExReleaseSpinLockExclusive as *const () as u64),
        ("ntoskrnl.exe", "KeIsExecutingDpc") => Some(shim_KeIsExecutingDpc as *const () as u64),
        ("ntoskrnl.exe", "KeSetTimer") => Some(shim_KeSetTimer as *const () as u64),
        ("ntoskrnl.exe", "EtwWriteTransfer") => Some(shim_EtwWriteTransfer as *const () as u64),
        ("ntoskrnl.exe", "KeReleaseInStackQueuedSpinLock") => Some(shim_KeReleaseInStackQueuedSpinLock as *const () as u64),
        ("ntoskrnl.exe", "KeAcquireInStackQueuedSpinLock") => Some(shim_KeAcquireInStackQueuedSpinLock as *const () as u64),
        ("ntoskrnl.exe", "PoRegisterPowerSettingCallback") => Some(shim_PoRegisterPowerSettingCallback as *const () as u64),
        ("ntoskrnl.exe", "PoFxStartDevicePowerManagement") => Some(shim_PoFxStartDevicePowerManagement as *const () as u64),
        ("ntoskrnl.exe", "IoOpenDeviceRegistryKey") => Some(crate::ntshim_impl::shim_IoOpenDeviceRegistryKey as *const () as u64),
        ("ntoskrnl.exe", "__C_specific_handler") => Some(crate::ntshim_impl::shim___C_specific_handler as *const () as u64),
        ("ntoskrnl.exe", "RtlAnsiCharToUnicodeChar") => Some(shim_RtlAnsiCharToUnicodeChar as *const () as u64),
        ("ntoskrnl.exe", "ExCancelTimer") => Some(shim_ExCancelTimer as *const () as u64),
        ("ntoskrnl.exe", "KeDetachProcess") => Some(shim_KeDetachProcess as *const () as u64),
        ("ntoskrnl.exe", "ExShareAddressSpaceWithDevice") => Some(shim_ExShareAddressSpaceWithDevice as *const () as u64),
        ("ntoskrnl.exe", "RtlUnicodeStringToInteger") => Some(shim_RtlUnicodeStringToInteger as *const () as u64),
        ("ntoskrnl.exe", "KeReleaseMutex") => Some(crate::ntshim_impl::shim_KeReleaseMutex as *const () as u64),
        ("ntoskrnl.exe", "IoAcquireRemoveLockEx") => Some(shim_IoAcquireRemoveLockEx as *const () as u64),
        ("ntoskrnl.exe", "IoReleaseRemoveLockEx") => Some(shim_IoReleaseRemoveLockEx as *const () as u64),
        ("ntoskrnl.exe", "ZwOpenSection") => Some(shim_ZwOpenSection as *const () as u64),
        ("ntoskrnl.exe", "ZwMapViewOfSection") => Some(shim_ZwMapViewOfSection as *const () as u64),
        ("ntoskrnl.exe", "MmMapIoSpaceEx") => Some(crate::ntshim_impl::shim_MmMapIoSpaceEx as *const () as u64),
        ("ntoskrnl.exe", "ZwUnmapViewOfSection") => Some(shim_ZwUnmapViewOfSection as *const () as u64),
        ("ntoskrnl.exe", "MmUnmapIoSpace") => Some(crate::ntshim_impl::shim_MmUnmapIoSpace as *const () as u64),
        ("ntoskrnl.exe", "KeInsertQueueDpc") => Some(crate::ntshim_impl::shim_KeInsertQueueDpc as *const () as u64),
        ("ntoskrnl.exe", "KeSynchronizeExecution") => Some(shim_KeSynchronizeExecution as *const () as u64),
        ("ntoskrnl.exe", "IoSetDevicePropertyData") => Some(shim_IoSetDevicePropertyData as *const () as u64),
        ("ntoskrnl.exe", "IoQueryFullDriverPath") => Some(shim_IoQueryFullDriverPath as *const () as u64),
        ("ntoskrnl.exe", "IoRegisterDeviceInterface") => Some(crate::ntshim_impl::shim_IoRegisterDeviceInterface as *const () as u64),
        ("ntoskrnl.exe", "IoSetDeviceInterfaceState") => Some(crate::ntshim_impl::shim_IoSetDeviceInterfaceState as *const () as u64),
        ("ntoskrnl.exe", "PoRequestPowerIrp") => Some(shim_PoRequestPowerIrp as *const () as u64),
        ("ntoskrnl.exe", "IoCsqRemoveNextIrp") => Some(shim_IoCsqRemoveNextIrp as *const () as u64),
        ("ntoskrnl.exe", "PoCallDriver") => Some(shim_PoCallDriver as *const () as u64),
        ("ntoskrnl.exe", "PoStartNextPowerIrp") => Some(shim_PoStartNextPowerIrp as *const () as u64),
        ("ntoskrnl.exe", "IoInvalidateDeviceState") => Some(shim_IoInvalidateDeviceState as *const () as u64),
        ("ntoskrnl.exe", "PoSetPowerState") => Some(shim_PoSetPowerState as *const () as u64),
        ("ntoskrnl.exe", "IoGetDriverObjectExtension") => Some(crate::ntshim_impl::shim_IoGetDriverObjectExtension as *const () as u64),
        ("ntoskrnl.exe", "IoInitializeRemoveLockEx") => Some(shim_IoInitializeRemoveLockEx as *const () as u64),
        ("ntoskrnl.exe", "IoAttachDeviceToDeviceStack") => Some(crate::ntshim_impl::shim_IoAttachDeviceToDeviceStack as *const () as u64),
        ("ntoskrnl.exe", "IoGetDeviceProperty") => Some(crate::ntshim_impl::shim_IoGetDeviceProperty as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeMutex") => Some(crate::ntshim_impl::shim_KeInitializeMutex as *const () as u64),
        ("ntoskrnl.exe", "ExQueryFastCacheDevLicense") => Some(shim_ExQueryFastCacheDevLicense as *const () as u64),
        ("ntoskrnl.exe", "RtlGetVersion") => Some(shim_RtlGetVersion as *const () as u64),
        ("ntoskrnl.exe", "ExGetFirmwareType") => Some(shim_ExGetFirmwareType as *const () as u64),
        ("ntoskrnl.exe", "IoDetachDevice") => Some(shim_IoDetachDevice as *const () as u64),
        ("ntoskrnl.exe", "IoAllocateDriverObjectExtension") => Some(crate::ntshim_impl::shim_IoAllocateDriverObjectExtension as *const () as u64),
        ("ntoskrnl.exe", "ExCreateCallback") => Some(shim_ExCreateCallback as *const () as u64),
        ("ntoskrnl.exe", "ExRegisterCallback") => Some(shim_ExRegisterCallback as *const () as u64),
        ("ntoskrnl.exe", "IoReportRootDevice") => Some(shim_IoReportRootDevice as *const () as u64),
        ("ntoskrnl.exe", "RtlCheckRegistryKey") => Some(shim_RtlCheckRegistryKey as *const () as u64),
        ("ntoskrnl.exe", "ExIsSoftBoot") => Some(shim_ExIsSoftBoot as *const () as u64),
        ("ntoskrnl.exe", "ExInitializeNPagedLookasideList") => Some(shim_ExInitializeNPagedLookasideList as *const () as u64),
        ("ntoskrnl.exe", "IoRegisterPlugPlayNotification") => Some(shim_IoRegisterPlugPlayNotification as *const () as u64),
        ("ntoskrnl.exe", "ExDeleteNPagedLookasideList") => Some(shim_ExDeleteNPagedLookasideList as *const () as u64),
        ("ntoskrnl.exe", "IoUnregisterPlugPlayNotificationEx") => Some(shim_IoUnregisterPlugPlayNotificationEx as *const () as u64),
        ("ntoskrnl.exe", "IoGetIommuInterface") => Some(shim_IoGetIommuInterface as *const () as u64),
        ("ntoskrnl.exe", "RtlIntegerToUnicodeString") => Some(shim_RtlIntegerToUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "RtlAppendUnicodeStringToString") => Some(crate::ntshim_impl::shim_RtlAppendUnicodeStringToString as *const () as u64),
        ("ntoskrnl.exe", "ExAllocatePoolWithTagPriority") => Some(crate::ntshim_impl::shim_ExAllocatePoolWithTagPriority as *const () as u64),
        ("ntoskrnl.exe", "IoGetDevicePropertyData") => Some(shim_IoGetDevicePropertyData as *const () as u64),
        ("ntoskrnl.exe", "InbvSetVirtualFrameBuffer") => Some(shim_InbvSetVirtualFrameBuffer as *const () as u64),
        ("ntoskrnl.exe", "IoConnectInterruptEx") => Some(crate::ntshim_impl::shim_IoConnectInterruptEx as *const () as u64),
        ("ntoskrnl.exe", "IoDisconnectInterruptEx") => Some(crate::ntshim_impl::shim_IoDisconnectInterruptEx as *const () as u64),
        ("ntoskrnl.exe", "IoForwardIrpSynchronously") => Some(shim_IoForwardIrpSynchronously as *const () as u64),
        ("ntoskrnl.exe", "IoCsqInsertIrp") => Some(shim_IoCsqInsertIrp as *const () as u64),
        ("ntoskrnl.exe", "IoReleaseRemoveLockAndWaitEx") => Some(shim_IoReleaseRemoveLockAndWaitEx as *const () as u64),
        ("ntoskrnl.exe", "IoCsqInitialize") => Some(shim_IoCsqInitialize as *const () as u64),
        ("ntoskrnl.exe", "RtlCreateUnicodeString") => Some(shim_RtlCreateUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "RtlGUIDFromString") => Some(shim_RtlGUIDFromString as *const () as u64),
        ("ntoskrnl.exe", "RtlStringFromGUID") => Some(shim_RtlStringFromGUID as *const () as u64),
        ("ntoskrnl.exe", "RtlUpcaseUnicodeString") => Some(crate::ntshim_impl::shim_RtlUpcaseUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "NtShutdownSystem") => Some(shim_NtShutdownSystem as *const () as u64),
        ("ntoskrnl.exe", "ObSetSecurityObjectByPointer") => Some(shim_ObSetSecurityObjectByPointer as *const () as u64),
        ("ntoskrnl.exe", "VerSetConditionMask") => Some(shim_VerSetConditionMask as *const () as u64),
        ("ntoskrnl.exe", "RtlVerifyVersionInfo") => Some(shim_RtlVerifyVersionInfo as *const () as u64),
        ("ntoskrnl.exe", "ExEnterCriticalRegionAndAcquireFastMutexUnsafe") => Some(shim_ExEnterCriticalRegionAndAcquireFastMutexUnsafe as *const () as u64),
        ("ntoskrnl.exe", "ExReleaseFastMutexUnsafeAndLeaveCriticalRegion") => Some(shim_ExReleaseFastMutexUnsafeAndLeaveCriticalRegion as *const () as u64),
        ("ntoskrnl.exe", "ObDereferenceObjectDeferDelete") => Some(shim_ObDereferenceObjectDeferDelete as *const () as u64),
        ("ntoskrnl.exe", "IoFreeIrp") => Some(crate::ntshim_impl::shim_IoFreeIrp as *const () as u64),
        ("ntoskrnl.exe", "IoAllocateIrp") => Some(crate::ntshim_impl::shim_IoAllocateIrp as *const () as u64),
        ("ntoskrnl.exe", "KeReadStateMutex") => Some(shim_KeReadStateMutex as *const () as u64),
        ("ntoskrnl.exe", "IoGetLowerDeviceObject") => Some(shim_IoGetLowerDeviceObject as *const () as u64),
        ("ntoskrnl.exe", "IoCancelIrp") => Some(shim_IoCancelIrp as *const () as u64),
        ("ntoskrnl.exe", "RtlAvlRemoveNode") => Some(shim_RtlAvlRemoveNode as *const () as u64),
        ("ntoskrnl.exe", "RtlAvlInsertNodeEx") => Some(shim_RtlAvlInsertNodeEx as *const () as u64),
        ("ntoskrnl.exe", "MmCreateMdl") => Some(crate::ntshim_impl::shim_MmCreateMdl as *const () as u64),
        ("ntoskrnl.exe", "KeTestSpinLock") => Some(shim_KeTestSpinLock as *const () as u64),
        ("ntoskrnl.exe", "MmGetPhysicalAddress") => Some(crate::ntshim_impl::shim_MmGetPhysicalAddress as *const () as u64),
        ("ntoskrnl.exe", "ObQueryNameString") => Some(shim_ObQueryNameString as *const () as u64),
        ("ntoskrnl.exe", "IoFileObjectType") => Some(shim_IoFileObjectType as *const () as u64),
        ("ntoskrnl.exe", "IoGetRelatedDeviceObject") => Some(crate::ntshim_impl::shim_IoGetRelatedDeviceObject as *const () as u64),
        ("ntoskrnl.exe", "RtlAppendStringToString") => Some(shim_RtlAppendStringToString as *const () as u64),
        ("ntoskrnl.exe", "IoUnregisterPlugPlayNotification") => Some(shim_IoUnregisterPlugPlayNotification as *const () as u64),
        ("ntoskrnl.exe", "ExUnregisterCallback") => Some(shim_ExUnregisterCallback as *const () as u64),
        ("ntoskrnl.exe", "ZwDeviceIoControlFile") => Some(shim_ZwDeviceIoControlFile as *const () as u64),
        ("ntoskrnl.exe", "RtlGenerateClass5Guid") => Some(shim_RtlGenerateClass5Guid as *const () as u64),
        ("ntoskrnl.exe", "IoCreateSymbolicLink") => Some(crate::ntshim_impl::shim_IoCreateSymbolicLink as *const () as u64),
        ("ntoskrnl.exe", "IoDeleteSymbolicLink") => Some(crate::ntshim_impl::shim_IoDeleteSymbolicLink as *const () as u64),
        ("ntoskrnl.exe", "RtlDeleteRegistryValue") => Some(shim_RtlDeleteRegistryValue as *const () as u64),
        ("ntoskrnl.exe", "RtlxAnsiStringToUnicodeSize") => Some(shim_RtlxAnsiStringToUnicodeSize as *const () as u64),
        ("ntoskrnl.exe", "ZwQuerySecurityObject") => Some(shim_ZwQuerySecurityObject as *const () as u64),
        ("ntoskrnl.exe", "RtlAddAccessAllowedAceEx") => Some(shim_RtlAddAccessAllowedAceEx as *const () as u64),
        ("ntoskrnl.exe", "RtlValidSecurityDescriptor") => Some(shim_RtlValidSecurityDescriptor as *const () as u64),
        ("ntoskrnl.exe", "KeInitializeGuardedMutex") => Some(shim_KeInitializeGuardedMutex as *const () as u64),
        ("ntoskrnl.exe", "KeAcquireGuardedMutex") => Some(shim_KeAcquireGuardedMutex as *const () as u64),
        ("ntoskrnl.exe", "KeReleaseGuardedMutex") => Some(shim_KeReleaseGuardedMutex as *const () as u64),
        ("ntoskrnl.exe", "IoSetDeviceInterfacePropertyData") => Some(shim_IoSetDeviceInterfacePropertyData as *const () as u64),
        ("ntoskrnl.exe", "RtlHashUnicodeString") => Some(shim_RtlHashUnicodeString as *const () as u64),
        ("ntoskrnl.exe", "ZwDeleteValueKey") => Some(shim_ZwDeleteValueKey as *const () as u64),
        ("ntoskrnl.exe", "ExReleasePushLockEx") => Some(shim_ExReleasePushLockEx as *const () as u64),
        ("ntoskrnl.exe", "RtlUnicodeStringToAnsiString") => Some(crate::ntshim_impl::shim_RtlUnicodeStringToAnsiString as *const () as u64),
        ("ntoskrnl.exe", "ExIsManufacturingModeEnabled") => Some(shim_ExIsManufacturingModeEnabled as *const () as u64),
        ("ntoskrnl.exe", "PsIsSystemProcess") => Some(shim_PsIsSystemProcess as *const () as u64),
        ("ntoskrnl.exe", "SeCreateAccessState") => Some(shim_SeCreateAccessState as *const () as u64),
        ("ntoskrnl.exe", "ObCheckObjectAccess") => Some(shim_ObCheckObjectAccess as *const () as u64),
        ("ntoskrnl.exe", "SeDeleteAccessState") => Some(shim_SeDeleteAccessState as *const () as u64),
        ("ntoskrnl.exe", "RtlFindExportedRoutineByName") => Some(shim_RtlFindExportedRoutineByName as *const () as u64),
        ("ntoskrnl.exe", "KeSetImportanceDpc") => Some(shim_KeSetImportanceDpc as *const () as u64),
        ("ntoskrnl.exe", "ExAllocateTimer") => Some(shim_ExAllocateTimer as *const () as u64),
        ("ntoskrnl.exe", "ExDeleteTimer") => Some(shim_ExDeleteTimer as *const () as u64),
        ("ntoskrnl.exe", "KeSetActualBasePriorityThread") => Some(shim_KeSetActualBasePriorityThread as *const () as u64),
        ("ntoskrnl.exe", "ExSetTimer") => Some(shim_ExSetTimer as *const () as u64),
        ("ntoskrnl.exe", "KeAttachProcess") => Some(shim_KeAttachProcess as *const () as u64),
        ("ntoskrnl.exe", "wcscmp") => Some(crate::ntshim_impl::shim_wcscmp as *const () as u64),
        ("watchdog.sys", "DisplayScenarioJournalDPIInfo") => Some(shim_DisplayScenarioJournalDPIInfo as *const () as u64),
        ("watchdog.sys", "DMgrReleaseGdiViewId") => Some(shim_DMgrReleaseGdiViewId as *const () as u64),
        ("watchdog.sys", "DMgrWriteDeviceCountToRegistry") => Some(shim_DMgrWriteDeviceCountToRegistry as *const () as u64),
        ("watchdog.sys", "DMgrAcquireGdiViewId") => Some(shim_DMgrAcquireGdiViewId as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdPresentTokenEvent") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdPresentTokenEvent as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdPresentTokenEvent") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdPresentTokenEvent as *const () as u64),
        ("watchdog.sys", "WdLogGetEventOrder") => Some(shim_WdLogGetEventOrder as *const () as u64),
        ("watchdog.sys", "DMgrGetSmbiosInfo") => Some(shim_DMgrGetSmbiosInfo as *const () as u64),
        ("watchdog.sys", "WdLogGetRecentEvents") => Some(shim_WdLogGetRecentEvents as *const () as u64),
        ("watchdog.sys", "WdDbgReportCancel") => Some(shim_WdDbgReportCancel as *const () as u64),
        ("watchdog.sys", "WdDbgReportQueryInfo") => Some(shim_WdDbgReportQueryInfo as *const () as u64),
        ("watchdog.sys", "WdDbgReportRecreate") => Some(shim_WdDbgReportRecreate as *const () as u64),
        ("watchdog.sys", "WdQueryDebugFlag") => Some(shim_WdQueryDebugFlag as *const () as u64),
        ("watchdog.sys", "WdDiagShutdown") => Some(shim_WdDiagShutdown as *const () as u64),
        ("watchdog.sys", "WdDiagInit") => Some(shim_WdDiagInit as *const () as u64),
        ("watchdog.sys", "SMgrUnregisterSessionChangeCallout") => Some(shim_SMgrUnregisterSessionChangeCallout as *const () as u64),
        ("watchdog.sys", "SMgrRegisterSessionChangeCallout") => Some(shim_SMgrRegisterSessionChangeCallout as *const () as u64),
        ("watchdog.sys", "WdInitialize") => Some(shim_WdInitialize as *const () as u64),
        ("watchdog.sys", "WdDbgCreateSnapshot") => Some(shim_WdDbgCreateSnapshot as *const () as u64),
        ("watchdog.sys", "WdDbgDestroySnapshot") => Some(shim_WdDbgDestroySnapshot as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdDmmEvent") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdDmmEvent as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdDmmEvent") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdDmmEvent as *const () as u64),
        ("watchdog.sys", "WdDbgReportComplete") => Some(shim_WdDbgReportComplete as *const () as u64),
        ("watchdog.sys", "WdDbgReportSecondaryData") => Some(shim_WdDbgReportSecondaryData as *const () as u64),
        ("watchdog.sys", "WdDbgReportCreate") => Some(shim_WdDbgReportCreate as *const () as u64),
        ("watchdog.sys", "WdDbgGetSecondaryDataMaxSize") => Some(shim_WdDbgGetSecondaryDataMaxSize as *const () as u64),
        ("watchdog.sys", "WdIsDebuggerPresent") => Some(shim_WdIsDebuggerPresent as *const () as u64),
        ("watchdog.sys", "WdDiagNotifyUser") => Some(shim_WdDiagNotifyUser as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdPower") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdPower as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdPower") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdPower as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdWarning") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdWarning as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdWarning") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdWarning as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdTrace") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdTrace as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdLowResource") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdLowResource as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdLowResource") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdLowResource as *const () as u64),
        ("watchdog.sys", "SMgrGdiCallout") => Some(shim_SMgrGdiCallout as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdEvent") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdEvent as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdEvent") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdEvent as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdAssertion") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdAssertion as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdAssertion") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdAssertion as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdCriticalError") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdCriticalError as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdCriticalError") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdCriticalError as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdError") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdError as *const () as u64),
        ("watchdog.sys", "WdpInterfaceReferenceNop") => Some(shim_WdpInterfaceReferenceNop as *const () as u64),
        ("watchdog.sys", "WdLogEvent5_WdTrace") => Some(crate::ntshim_impl::shim_WdLogEvent5_WdTrace as *const () as u64),
        ("watchdog.sys", "DMgrIsSetupRunning") => Some(shim_DMgrIsSetupRunning as *const () as u64),
        ("watchdog.sys", "DisplayLogSetMonitorPowerStage") => Some(shim_DisplayLogSetMonitorPowerStage as *const () as u64),
        ("watchdog.sys", "DisplayRestoreVidPnResult") => Some(shim_DisplayRestoreVidPnResult as *const () as u64),
        ("watchdog.sys", "DisplayScenarioJournalSetSetTimingPathInfo") => Some(shim_DisplayScenarioJournalSetSetTimingPathInfo as *const () as u64),
        ("watchdog.sys", "DisplayScenarioJournalSetCommitVidPnStatus") => Some(shim_DisplayScenarioJournalSetCommitVidPnStatus as *const () as u64),
        ("watchdog.sys", "DisplayScenarioJournalCCDRetrieval") => Some(shim_DisplayScenarioJournalCCDRetrieval as *const () as u64),
        ("watchdog.sys", "WdLogNewEntry5_WdError") => Some(crate::ntshim_impl::shim_WdLogNewEntry5_WdError as *const () as u64),
        ("watchdog.sys", "DisplayScenarioJournalVidPnSourceVisibility") => Some(shim_DisplayScenarioJournalVidPnSourceVisibility as *const () as u64),
        _ => None,
    }
}

/// Look up a shimmed import by (lowercased module, ordinal).
pub fn lookup_ordinal(module: &str, ordinal: u16) -> Option<u64> {
    match (module, ordinal) {
        ("ntoskrnl.exe", 2) => Some(shim_ntoskrnl_ord2 as *const () as u64),
        _ => None,
    }
}

// Generic stubs (macro-generated: log once, return 0).
crate::shim_fn!(shim_DMgrAcquireGdiViewId);
crate::shim_fn!(shim_DMgrGetSmbiosInfo);
crate::shim_fn!(shim_DMgrIsSetupRunning);
crate::shim_fn!(shim_DMgrReleaseGdiViewId);
crate::shim_fn!(shim_DMgrWriteDeviceCountToRegistry);
crate::shim_fn!(shim_DbgkWerCaptureLiveKernelDump);
crate::shim_fn!(shim_DisplayLogSetMonitorPowerStage);
crate::shim_fn!(shim_DisplayRestoreVidPnResult);
crate::shim_fn!(shim_DisplayScenarioJournalCCDRetrieval);
crate::shim_fn!(shim_DisplayScenarioJournalDPIInfo);
crate::shim_fn!(shim_DisplayScenarioJournalSetCommitVidPnStatus);
crate::shim_fn!(shim_DisplayScenarioJournalSetSetTimingPathInfo);
crate::shim_fn!(shim_DisplayScenarioJournalVidPnSourceVisibility);
crate::shim_fn!(shim_EtwActivityIdControl);
crate::shim_fn!(shim_EtwSetInformation);
crate::shim_fn!(shim_EtwWriteTransfer);
crate::shim_fn!(shim_EtwpDisableStackWalkApc);
crate::shim_fn!(shim_EtwpReenableStackWalkApc);
crate::shim_fn!(shim_ExAcquireFastMutex);
crate::shim_fn!(shim_ExAcquirePushLockExclusiveEx);
crate::shim_fn!(shim_ExAcquirePushLockSharedEx);
crate::shim_fn!(shim_ExAcquireResourceExclusiveLite);
crate::shim_fn!(shim_ExAcquireResourceSharedLite);
crate::shim_fn!(shim_ExAcquireRundownProtection);
crate::shim_fn!(shim_ExAcquireSpinLockExclusive);
crate::shim_fn!(shim_ExAcquireSpinLockShared);
crate::shim_fn!(shim_ExAcquireSpinLockSharedAtDpcLevel);
crate::shim_fn!(shim_ExAllocateTimer);
crate::shim_fn!(shim_ExCancelTimer);
crate::shim_fn!(shim_ExCreateCallback);
crate::shim_fn!(shim_ExDeleteLookasideListEx);
crate::shim_fn!(shim_ExDeleteNPagedLookasideList);
crate::shim_fn!(shim_ExDeletePagedLookasideList);
crate::shim_fn!(shim_ExDeleteResourceLite);
crate::shim_fn!(shim_ExDeleteTimer);
crate::shim_fn!(shim_ExEnterCriticalRegionAndAcquireFastMutexUnsafe);
crate::shim_fn!(shim_ExEventObjectType);
crate::shim_fn!(shim_ExGetFirmwareType);
crate::shim_fn!(shim_ExGetPreviousMode);
crate::shim_fn!(shim_ExInitializeLookasideListEx);
crate::shim_fn!(shim_ExInitializeNPagedLookasideList);
crate::shim_fn!(shim_ExInitializePagedLookasideList);
crate::shim_fn!(shim_ExInitializeResourceLite);
crate::shim_fn!(shim_ExInitializeRundownProtection);
crate::shim_fn!(shim_ExInterlockedInsertTailList);
crate::shim_fn!(shim_ExInterlockedRemoveHeadList);
crate::shim_fn!(shim_ExIsManufacturingModeEnabled);
crate::shim_fn!(shim_ExIsResourceAcquiredExclusiveLite);
crate::shim_fn!(shim_ExIsResourceAcquiredSharedLite);
crate::shim_fn!(shim_ExIsSoftBoot);
crate::shim_fn!(shim_ExQueryDepthSList);
crate::shim_fn!(shim_ExQueryFastCacheDevLicense);
crate::shim_fn!(shim_ExQueryWnfStateData);
crate::shim_fn!(shim_ExQueueWorkItem);
crate::shim_fn!(shim_ExRaiseDatatypeMisalignment);
crate::shim_fn!(shim_ExReInitializeRundownProtection);
crate::shim_fn!(shim_ExRegisterCallback);
crate::shim_fn!(shim_ExReleaseFastMutex);
crate::shim_fn!(shim_ExReleaseFastMutexUnsafeAndLeaveCriticalRegion);
crate::shim_fn!(shim_ExReleasePushLockEx);
crate::shim_fn!(shim_ExReleasePushLockExclusiveEx);
crate::shim_fn!(shim_ExReleasePushLockSharedEx);
crate::shim_fn!(shim_ExReleaseResourceLite);
crate::shim_fn!(shim_ExReleaseRundownProtection);
crate::shim_fn!(shim_ExReleaseSpinLockExclusive);
crate::shim_fn!(shim_ExReleaseSpinLockShared);
crate::shim_fn!(shim_ExReleaseSpinLockSharedFromDpcLevel);
crate::shim_fn!(shim_ExSemaphoreObjectType);
crate::shim_fn!(shim_ExSetTimer);
crate::shim_fn!(shim_ExShareAddressSpaceWithDevice);
crate::shim_fn!(shim_ExSubscribeWnfStateChange);
crate::shim_fn!(shim_ExSystemExceptionFilter);
crate::shim_fn!(shim_ExSystemTimeToLocalTime);
crate::shim_fn!(shim_ExTryAcquirePushLockExclusiveEx);
crate::shim_fn!(shim_ExTryAcquirePushLockSharedEx);
crate::shim_fn!(shim_ExUnregisterCallback);
crate::shim_fn!(shim_ExUnsubscribeWnfStateChange);
crate::shim_fn!(shim_ExUuidCreate);
crate::shim_fn!(shim_ExWaitForRundownProtectionRelease);
crate::shim_fn!(shim_ExpInterlockedPopEntrySList);
crate::shim_fn!(shim_ExpInterlockedPushEntrySList);
crate::shim_fn!(shim_InbvNotifyDisplayOwnershipChange);
crate::shim_fn!(shim_InbvSetVirtualFrameBuffer);
crate::shim_fn!(shim_InitializeSListHead);
crate::shim_fn!(shim_IoAcquireRemoveLockEx);
crate::shim_fn!(shim_IoAllocateMdl);
crate::shim_fn!(shim_IoBuildSynchronousFsdRequest);
crate::shim_fn!(shim_IoCancelIrp);
crate::shim_fn!(shim_IoCreateNotificationEvent);
crate::shim_fn!(shim_IoCsqInitialize);
crate::shim_fn!(shim_IoCsqInsertIrp);
crate::shim_fn!(shim_IoCsqRemoveNextIrp);
crate::shim_fn!(shim_IoDetachDevice);
crate::shim_fn!(shim_IoDeviceObjectType);
crate::shim_fn!(shim_IoFileObjectType);
crate::shim_fn!(shim_IoForwardIrpSynchronously);
crate::shim_fn!(shim_IoFreeMdl);
crate::shim_fn!(shim_IoGetDeviceAttachmentBaseRef);
crate::shim_fn!(shim_IoGetDeviceInterfaces);
crate::shim_fn!(shim_IoGetDevicePropertyData);
crate::shim_fn!(shim_IoGetIommuInterface);
crate::shim_fn!(shim_IoGetLowerDeviceObject);
crate::shim_fn!(shim_IoInitializeRemoveLockEx);
crate::shim_fn!(shim_IoInitializeWorkItem);
crate::shim_fn!(shim_IoInvalidateDeviceRelations);
crate::shim_fn!(shim_IoInvalidateDeviceState);
crate::shim_fn!(shim_IoIsWdmVersionAvailable);
crate::shim_fn!(shim_IoQueryFullDriverPath);
crate::shim_fn!(shim_IoQueueWorkItemEx);
crate::shim_fn!(shim_IoRegisterPlugPlayNotification);
crate::shim_fn!(shim_IoRegisterShutdownNotification);
crate::shim_fn!(shim_IoReleaseRemoveLockAndWaitEx);
crate::shim_fn!(shim_IoReleaseRemoveLockEx);
crate::shim_fn!(shim_IoReportRootDevice);
crate::shim_fn!(shim_IoSetDeviceInterfacePropertyData);
crate::shim_fn!(shim_IoSetDevicePropertyData);
crate::shim_fn!(shim_IoSizeofWorkItem);
crate::shim_fn!(shim_IoUnregisterPlugPlayNotification);
crate::shim_fn!(shim_IoUnregisterPlugPlayNotificationEx);
crate::shim_fn!(shim_IoUnregisterShutdownNotification);
crate::shim_fn!(shim_IofCompleteRequest);
crate::shim_fn!(shim_KdDebuggerEnabled);
crate::shim_fn!(shim_KdRefreshDebuggerNotPresent);
crate::shim_fn!(shim_KeAcquireGuardedMutex);
crate::shim_fn!(shim_KeAcquireInStackQueuedSpinLock);
crate::shim_fn!(shim_KeAcquireInStackQueuedSpinLockAtDpcLevel);
crate::shim_fn!(shim_KeAreAllApcsDisabled);
crate::shim_fn!(shim_KeAttachProcess);
crate::shim_fn!(shim_KeCancelTimer);
crate::shim_fn!(shim_KeDeregisterBugCheckReasonCallback);
crate::shim_fn!(shim_KeDetachProcess);
crate::shim_fn!(shim_KeEnterCriticalRegion);
crate::shim_fn!(shim_KeFlushQueuedDpcs);
crate::shim_fn!(shim_KeInitializeGuardedMutex);
crate::shim_fn!(shim_KeInitializeTimer);
crate::shim_fn!(shim_KeInitializeTimerEx);
crate::shim_fn!(shim_KeIsAttachedProcess);
crate::shim_fn!(shim_KeIsExecutingDpc);
crate::shim_fn!(shim_KeLeaveCriticalRegion);
crate::shim_fn!(shim_KePulseEvent);
crate::shim_fn!(shim_KeQueryInterruptTimePrecise);
crate::shim_fn!(shim_KeQueryRuntimeThread);
crate::shim_fn!(shim_KeQueryTimeIncrement);
crate::shim_fn!(shim_KeQueryUnbiasedInterruptTime);
crate::shim_fn!(shim_KeReadStateEvent);
crate::shim_fn!(shim_KeReadStateMutex);
crate::shim_fn!(shim_KeRegisterBugCheckReasonCallback);
crate::shim_fn!(shim_KeReleaseGuardedMutex);
crate::shim_fn!(shim_KeReleaseInStackQueuedSpinLock);
crate::shim_fn!(shim_KeReleaseInStackQueuedSpinLockFromDpcLevel);
crate::shim_fn!(shim_KeSetActualBasePriorityThread);
crate::shim_fn!(shim_KeSetImportanceDpc);
crate::shim_fn!(shim_KeSetTimer);
crate::shim_fn!(shim_KeSetTimerEx);
crate::shim_fn!(shim_KeStackAttachProcess);
crate::shim_fn!(shim_KeSynchronizeExecution);
crate::shim_fn!(shim_KeTestSpinLock);
crate::shim_fn!(shim_KeUnstackDetachProcess);
crate::shim_fn!(shim_KeWaitForMultipleObjects);
crate::shim_fn!(shim_KfRaiseIrql);
crate::shim_fn!(shim_KiBugCheckData);
crate::shim_fn!(shim_KsrClaimPersistedMemory);
crate::shim_fn!(shim_KsrEnumeratePersistedMemory);
crate::shim_fn!(shim_KsrFreePersistedMemory);
crate::shim_fn!(shim_KsrGetFirmwareInformation);
crate::shim_fn!(shim_KsrMdlToMemoryRuns);
crate::shim_fn!(shim_KsrPersistMemoryWithMetadata);
crate::shim_fn!(shim_KsrQueryMetadata);
crate::shim_fn!(shim_LdrResFindResource);
crate::shim_fn!(shim_LpcPortObjectType);
crate::shim_fn!(shim_MmAllocatePagesForMdlEx);
crate::shim_fn!(shim_MmCreateSection);
crate::shim_fn!(shim_MmFreePagesFromMdl);
crate::shim_fn!(shim_MmMapViewInSessionSpace);
crate::shim_fn!(shim_MmMapViewInSystemSpace);
crate::shim_fn!(shim_MmMapViewInSystemSpaceEx);
crate::shim_fn!(shim_MmMapViewOfSection);
crate::shim_fn!(shim_MmRotatePhysicalView);
crate::shim_fn!(shim_MmSectionObjectType);
crate::shim_fn!(shim_MmSecureVirtualMemory);
crate::shim_fn!(shim_MmUnmapLockedPages);
crate::shim_fn!(shim_MmUnmapViewInSessionSpace);
crate::shim_fn!(shim_MmUnmapViewInSystemSpace);
crate::shim_fn!(shim_MmUnmapViewOfSection);
crate::shim_fn!(shim_MmUnsecureVirtualMemory);
crate::shim_fn!(shim_MmUserProbeAddress);
crate::shim_fn!(shim_NtClose);
crate::shim_fn!(shim_NtShutdownSystem);
crate::shim_fn!(shim_ObCheckObjectAccess);
crate::shim_fn!(shim_ObCloseHandle);
crate::shim_fn!(shim_ObCreateObjectType);
crate::shim_fn!(shim_ObDeleteCapturedInsertInfo);
crate::shim_fn!(shim_ObDereferenceObjectDeferDelete);
crate::shim_fn!(shim_ObDuplicateObject);
crate::shim_fn!(shim_ObGetObjectSecurity);
crate::shim_fn!(shim_ObGetObjectType);
crate::shim_fn!(shim_ObInsertObject);
crate::shim_fn!(shim_ObIsKernelHandle);
crate::shim_fn!(shim_ObOpenObjectByName);
crate::shim_fn!(shim_ObOpenObjectByPointer);
crate::shim_fn!(shim_ObQueryNameString);
crate::shim_fn!(shim_ObReferenceObjectByHandleWithTag);
crate::shim_fn!(shim_ObReleaseObjectSecurity);
crate::shim_fn!(shim_ObSetSecurityObjectByPointer);
crate::shim_fn!(shim_ObfDereferenceObjectWithTag);
crate::shim_fn!(shim_PoCallDriver);
crate::shim_fn!(shim_PoFxActivateComponent);
crate::shim_fn!(shim_PoFxCompleteDevicePowerNotRequired);
crate::shim_fn!(shim_PoFxCompleteDirectedPowerDown);
crate::shim_fn!(shim_PoFxCompleteIdleCondition);
crate::shim_fn!(shim_PoFxCompleteIdleState);
crate::shim_fn!(shim_PoFxIdleComponent);
crate::shim_fn!(shim_PoFxPowerControl);
crate::shim_fn!(shim_PoFxReportDevicePoweredOn);
crate::shim_fn!(shim_PoFxSetComponentLatency);
crate::shim_fn!(shim_PoFxSetComponentResidency);
crate::shim_fn!(shim_PoFxSetDeviceIdleTimeout);
crate::shim_fn!(shim_PoFxStartDevicePowerManagement);
crate::shim_fn!(shim_PoNotifyVSyncChange);
crate::shim_fn!(shim_PoRegisterPowerSettingCallback);
crate::shim_fn!(shim_PoRequestPowerIrp);
crate::shim_fn!(shim_PoSetPowerState);
crate::shim_fn!(shim_PoStartNextPowerIrp);
crate::shim_fn!(shim_PoUnregisterPowerSettingCallback);
crate::shim_fn!(shim_ProbeForWrite);
crate::shim_fn!(shim_PsAttachSiloToCurrentThread);
crate::shim_fn!(shim_PsDereferencePrimaryToken);
crate::shim_fn!(shim_PsDetachSiloFromCurrentThread);
crate::shim_fn!(shim_PsGetCurrentProcessSessionId);
crate::shim_fn!(shim_PsGetCurrentServerSilo);
crate::shim_fn!(shim_PsGetCurrentThreadPreviousMode);
crate::shim_fn!(shim_PsGetCurrentThreadProcess);
crate::shim_fn!(shim_PsGetHostSilo);
crate::shim_fn!(shim_PsGetProcessDxgProcess);
crate::shim_fn!(shim_PsGetProcessExitProcessCalled);
crate::shim_fn!(shim_PsGetProcessExitStatus);
crate::shim_fn!(shim_PsGetProcessServerSilo);
crate::shim_fn!(shim_PsGetProcessSessionId);
crate::shim_fn!(shim_PsGetProcessSessionIdEx);
crate::shim_fn!(shim_PsGetProcessWow64Process);
crate::shim_fn!(shim_PsGetServerSiloServiceSessionId);
crate::shim_fn!(shim_PsGetThreadProcess);
crate::shim_fn!(shim_PsGetThreadProperty);
crate::shim_fn!(shim_PsGetThreadSessionId);
crate::shim_fn!(shim_PsGetThreadWin32Thread);
crate::shim_fn!(shim_PsInitialSystemProcess);
crate::shim_fn!(shim_PsIsHostSilo);
crate::shim_fn!(shim_PsIsProtectedProcess);
crate::shim_fn!(shim_PsIsProtectedProcessLight);
crate::shim_fn!(shim_PsIsSystemProcess);
crate::shim_fn!(shim_PsIsThreadTerminating);
crate::shim_fn!(shim_PsLookupProcessByProcessId);
crate::shim_fn!(shim_PsProcessType);
crate::shim_fn!(shim_PsReferencePrimaryToken);
crate::shim_fn!(shim_PsSetCreateProcessNotifyRoutineEx);
crate::shim_fn!(shim_PsSetProcessDxgProcess);
crate::shim_fn!(shim_PsSetThreadProperty);
crate::shim_fn!(shim_RtlAbsoluteToSelfRelativeSD);
crate::shim_fn!(shim_RtlAddAccessAllowedAce);
crate::shim_fn!(shim_RtlAddAccessAllowedAceEx);
crate::shim_fn!(shim_RtlAddAce);
crate::shim_fn!(shim_RtlAnsiCharToUnicodeChar);
crate::shim_fn!(shim_RtlAppendStringToString);
crate::shim_fn!(shim_RtlAppendUnicodeToString);
crate::shim_fn!(shim_RtlAvlInsertNodeEx);
crate::shim_fn!(shim_RtlAvlRemoveNode);
crate::shim_fn!(shim_RtlCapabilityCheck);
crate::shim_fn!(shim_RtlCaptureStackBackTrace);
crate::shim_fn!(shim_RtlCheckRegistryKey);
crate::shim_fn!(shim_RtlCheckTokenMembership);
crate::shim_fn!(shim_RtlClearBits);
crate::shim_fn!(shim_RtlCompareUnicodeStrings);
crate::shim_fn!(shim_RtlCopyLuid);
crate::shim_fn!(shim_RtlCopySid);
crate::shim_fn!(shim_RtlCreateAcl);
crate::shim_fn!(shim_RtlCreateSecurityDescriptor);
crate::shim_fn!(shim_RtlCreateUnicodeString);
crate::shim_fn!(shim_RtlDeleteElementGenericTable);
crate::shim_fn!(shim_RtlDeleteRegistryValue);
crate::shim_fn!(shim_RtlEnumerateGenericTableWithoutSplaying);
crate::shim_fn!(shim_RtlEqualSid);
crate::shim_fn!(shim_RtlFindClearBitsAndSet);
crate::shim_fn!(shim_RtlFindExportedRoutineByName);
crate::shim_fn!(shim_RtlFormatCurrentUserKeyPath);
crate::shim_fn!(shim_RtlGUIDFromString);
crate::shim_fn!(shim_RtlGenerateClass5Guid);
crate::shim_fn!(shim_RtlGetAce);
crate::shim_fn!(shim_RtlGetActiveConsoleId);
crate::shim_fn!(shim_RtlGetDaclSecurityDescriptor);
crate::shim_fn!(shim_RtlGetElementGenericTable);
crate::shim_fn!(shim_RtlGetGroupSecurityDescriptor);
crate::shim_fn!(shim_RtlGetNtProductType);
crate::shim_fn!(shim_RtlGetNtSystemRoot);
crate::shim_fn!(shim_RtlGetOwnerSecurityDescriptor);
crate::shim_fn!(shim_RtlGetProductInfo);
crate::shim_fn!(shim_RtlGetSaclSecurityDescriptor);
crate::shim_fn!(shim_RtlGetSuiteMask);
crate::shim_fn!(shim_RtlGetVersion);
crate::shim_fn!(shim_RtlHashUnicodeString);
crate::shim_fn!(shim_RtlInitializeBitMap);
crate::shim_fn!(shim_RtlInitializeGenericTable);
crate::shim_fn!(shim_RtlInsertElementGenericTable);
crate::shim_fn!(shim_RtlInt64ToUnicodeString);
crate::shim_fn!(shim_RtlIntegerToUnicodeString);
crate::shim_fn!(shim_RtlIsMultiSessionSku);
crate::shim_fn!(shim_RtlLengthSecurityDescriptor);
crate::shim_fn!(shim_RtlLengthSid);
crate::shim_fn!(shim_RtlMapGenericMask);
crate::shim_fn!(shim_RtlNotifyFeatureUsage);
crate::shim_fn!(shim_RtlNumberGenericTableElements);
crate::shim_fn!(shim_RtlNumberOfClearBits);
crate::shim_fn!(shim_RtlQueryFeatureConfiguration);
crate::shim_fn!(shim_RtlQueryFeatureConfigurationChangeStamp);
crate::shim_fn!(shim_RtlQueryRegistryValuesEx);
crate::shim_fn!(shim_RtlRegisterFeatureConfigurationChangeNotification);
crate::shim_fn!(shim_RtlSetDaclSecurityDescriptor);
crate::shim_fn!(shim_RtlSetGroupSecurityDescriptor);
crate::shim_fn!(shim_RtlSetOwnerSecurityDescriptor);
crate::shim_fn!(shim_RtlStringFromGUID);
crate::shim_fn!(shim_RtlSubAuthorityCountSid);
crate::shim_fn!(shim_RtlUnicodeStringToInteger);
crate::shim_fn!(shim_RtlUnregisterFeatureConfigurationChangeNotification);
crate::shim_fn!(shim_RtlValidSecurityDescriptor);
crate::shim_fn!(shim_RtlVerifyVersionInfo);
crate::shim_fn!(shim_RtlWriteRegistryValue);
crate::shim_fn!(shim_RtlxAnsiStringToUnicodeSize);
crate::shim_fn!(shim_SMgrGdiCallout);
crate::shim_fn!(shim_SMgrRegisterSessionChangeCallout);
crate::shim_fn!(shim_SMgrUnregisterSessionChangeCallout);
crate::shim_fn!(shim_SeAccessCheck);
crate::shim_fn!(shim_SeCaptureSecurityDescriptor);
crate::shim_fn!(shim_SeCaptureSubjectContext);
crate::shim_fn!(shim_SeCreateAccessState);
crate::shim_fn!(shim_SeDeleteAccessState);
crate::shim_fn!(shim_SeExports);
crate::shim_fn!(shim_SeQueryInformationToken);
crate::shim_fn!(shim_SeReleaseSubjectContext);
crate::shim_fn!(shim_SeSecurityAttributePresent);
crate::shim_fn!(shim_TtmNotifyDeviceArrival);
crate::shim_fn!(shim_TtmNotifyDeviceDeparture);
crate::shim_fn!(shim_VerSetConditionMask);
crate::shim_fn!(shim_WdDbgCreateSnapshot);
crate::shim_fn!(shim_WdDbgDestroySnapshot);
crate::shim_fn!(shim_WdDbgGetSecondaryDataMaxSize);
crate::shim_fn!(shim_WdDbgReportCancel);
crate::shim_fn!(shim_WdDbgReportComplete);
crate::shim_fn!(shim_WdDbgReportCreate);
crate::shim_fn!(shim_WdDbgReportQueryInfo);
crate::shim_fn!(shim_WdDbgReportRecreate);
crate::shim_fn!(shim_WdDbgReportSecondaryData);
crate::shim_fn!(shim_WdDiagInit);
crate::shim_fn!(shim_WdDiagNotifyUser);
crate::shim_fn!(shim_WdDiagShutdown);
crate::shim_fn!(shim_WdInitialize);
crate::shim_fn!(shim_WdIsDebuggerPresent);
crate::shim_fn!(shim_WdLogGetEventOrder);
crate::shim_fn!(shim_WdLogGetRecentEvents);
crate::shim_fn!(shim_WdQueryDebugFlag);
crate::shim_fn!(shim_WdpInterfaceReferenceNop);
crate::shim_fn!(shim_WmiSystemControl);
crate::shim_fn!(shim_ZwAllocateLocallyUniqueId);
crate::shim_fn!(shim_ZwAllocateVirtualMemory);
crate::shim_fn!(shim_ZwAlpcConnectPort);
crate::shim_fn!(shim_ZwAlpcDisconnectPort);
crate::shim_fn!(shim_ZwAlpcQueryInformation);
crate::shim_fn!(shim_ZwAlpcSendWaitReceivePort);
crate::shim_fn!(shim_ZwClearEvent);
crate::shim_fn!(shim_ZwClose);
crate::shim_fn!(shim_ZwCreateEvent);
crate::shim_fn!(shim_ZwCreateKey);
crate::shim_fn!(shim_ZwCreateSection);
crate::shim_fn!(shim_ZwDeleteFile);
crate::shim_fn!(shim_ZwDeleteKey);
crate::shim_fn!(shim_ZwDeleteValueKey);
crate::shim_fn!(shim_ZwDeviceIoControlFile);
crate::shim_fn!(shim_ZwEnumerateKey);
crate::shim_fn!(shim_ZwEnumerateValueKey);
crate::shim_fn!(shim_ZwFreeVirtualMemory);
crate::shim_fn!(shim_ZwMapViewOfSection);
crate::shim_fn!(shim_ZwOpenKey);
crate::shim_fn!(shim_ZwOpenProcess);
crate::shim_fn!(shim_ZwOpenProcessTokenEx);
crate::shim_fn!(shim_ZwOpenSection);
crate::shim_fn!(shim_ZwOpenThreadTokenEx);
crate::shim_fn!(shim_ZwPowerInformation);
crate::shim_fn!(shim_ZwQueryDirectoryFile);
crate::shim_fn!(shim_ZwQueryInformationFile);
crate::shim_fn!(shim_ZwQueryInformationProcess);
crate::shim_fn!(shim_ZwQueryInformationToken);
crate::shim_fn!(shim_ZwQueryKey);
crate::shim_fn!(shim_ZwQueryLicenseValue);
crate::shim_fn!(shim_ZwQuerySection);
crate::shim_fn!(shim_ZwQuerySecurityObject);
crate::shim_fn!(shim_ZwQuerySystemInformation);
crate::shim_fn!(shim_ZwQueryValueKey);
crate::shim_fn!(shim_ZwQueryVirtualMemory);
crate::shim_fn!(shim_ZwQueryWnfStateData);
crate::shim_fn!(shim_ZwReadFile);
crate::shim_fn!(shim_ZwSetEvent);
crate::shim_fn!(shim_ZwSetInformationFile);
crate::shim_fn!(shim_ZwSetSecurityObject);
crate::shim_fn!(shim_ZwSetSystemInformation);
crate::shim_fn!(shim_ZwSetValueKey);
crate::shim_fn!(shim_ZwTerminateProcess);
crate::shim_fn!(shim_ZwUnmapViewOfSection);
crate::shim_fn!(shim_ZwUpdateWnfStateData);
crate::shim_fn!(shim_ZwWaitForMultipleObjects);
crate::shim_fn!(shim_ZwWaitForSingleObject);
crate::shim_fn!(shim_ZwWriteFile);
crate::shim_fn!(shim_ZwYieldExecution);
crate::shim_fn!(shim__snwprintf);
crate::shim_fn!(shim__vsnwprintf);
crate::shim_fn!(shim__wcslwr);

crate::shim_fn!(shim_bsearch);
crate::shim_fn!(shim_qsort);
crate::shim_fn!(shim_vswprintf_s);
crate::shim_fn!(shim_wcschr);
crate::shim_fn!(shim_wcsncmp);
crate::shim_fn!(shim_wcsncpy_s);
crate::shim_fn!(shim_wcsnlen);
crate::shim_fn!(shim_wcsrchr);
crate::shim_fn!(shim_wcsstr);
crate::shim_fn!(shim_x86BiosCall);
crate::shim_fn!(shim_ntoskrnl_ord2);
