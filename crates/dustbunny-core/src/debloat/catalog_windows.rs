//! The Windows 11 catalog.
//!
//! Operations are registry values, Appx packages, one service start mode,
//! scheduled tasks, and startup entries discovered on the live system. UAC,
//! Defender, the firewall, Windows Update, BitLocker, and Store infrastructure
//! are never touched.

use super::catalog::{
    appx, category, delete_value, finalize, power_plan, registry, scheduled_task, service,
    set_binary, set_dword, set_string, tweak,
};
use super::types::{Catalog, PresetTier, RegistryHive, Restart, Risk, TargetPlatform};

const HKCU: RegistryHive = RegistryHive::CurrentUser;
const HKLM: RegistryHive = RegistryHive::LocalMachine;

const EXPLORER_ADVANCED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const CONTENT_DELIVERY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager";
const POLICIES_EXPLORER: &str = "Software\\Policies\\Microsoft\\Windows\\Explorer";
const POLICIES_EDGE: &str = "SOFTWARE\\Policies\\Microsoft\\Edge";
const POLICIES_CLOUD: &str = "SOFTWARE\\Policies\\Microsoft\\Windows\\CloudContent";
const POLICIES_WINDOWS_SEARCH: &str = "SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Search";
const THEMES_PERSONALIZE: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const INPUT_PERSONALIZATION: &str = "Software\\Microsoft\\InputPersonalization";

struct BloatApp {
    id: &'static str,
    package: &'static str,
    winget_id: Option<&'static str>,
    name: &'static str,
    summary: &'static str,
}

const BLOAT_APPS: &[BloatApp] = &[
    BloatApp {
        id: "win.bloat.clipchamp",
        package: "Clipchamp.Clipchamp",
        winget_id: Some("9P1J8S7CCWWT"),
        name: "Clipchamp video editor",
        summary: "Removes the Clipchamp video editor that ships with Windows 11.",
    },
    BloatApp {
        id: "win.bloat.3d-builder",
        package: "Microsoft.3DBuilder",
        winget_id: Some("9WZDNCRFJ3T6"),
        name: "3D Builder",
        summary: "Removes the 3D Builder modeling app.",
    },
    BloatApp {
        id: "win.bloat.solitaire",
        package: "Microsoft.MicrosoftSolitaireCollection",
        winget_id: Some("9WZDNCRFHWD2"),
        name: "Solitaire Collection",
        summary: "Removes the bundled Solitaire game and its sponsored content.",
    },
    BloatApp {
        id: "win.bloat.news",
        package: "Microsoft.BingNews",
        winget_id: Some("9WZDNCRFHVFW"),
        name: "Microsoft News",
        summary: "Removes the MSN News app.",
    },
    BloatApp {
        id: "win.bloat.weather",
        package: "Microsoft.BingWeather",
        winget_id: Some("9WZDNCRFJ3Q2"),
        name: "MSN Weather",
        summary: "Removes the MSN Weather app.",
    },
    BloatApp {
        id: "win.bloat.sports",
        package: "Microsoft.BingSports",
        winget_id: Some("9WZDNCRFHVH4"),
        name: "MSN Sports",
        summary: "Removes the MSN Sports app.",
    },
    BloatApp {
        id: "win.bloat.finance",
        package: "Microsoft.BingFinance",
        winget_id: Some("9WZDNCRFHV4V"),
        name: "MSN Money",
        summary: "Removes the MSN Money / Finance app.",
    },
    BloatApp {
        id: "win.bloat.tips",
        package: "Microsoft.Getstarted",
        winget_id: None,
        name: "Tips",
        summary: "Removes the Tips app and its suggestion feed.",
    },
    BloatApp {
        id: "win.bloat.get-help",
        package: "Microsoft.GetHelp",
        winget_id: Some("9PKDZBMV1H3T"),
        name: "Get Help",
        summary: "Removes the bundled Get Help support app.",
    },
    BloatApp {
        id: "win.bloat.feedback-hub",
        package: "Microsoft.WindowsFeedbackHub",
        winget_id: Some("9NBLGGH4R32N"),
        name: "Feedback Hub",
        summary: "Removes the Feedback Hub app.",
    },
    BloatApp {
        id: "win.bloat.maps",
        package: "Microsoft.WindowsMaps",
        winget_id: Some("9WZDNCRDTBVB"),
        name: "Windows Maps",
        summary: "Removes the Windows Maps app.",
    },
    BloatApp {
        id: "win.bloat.teams-consumer",
        package: "MicrosoftTeams",
        winget_id: None,
        name: "Teams (consumer)",
        summary: "Removes the consumer Teams app that is pinned for new accounts.",
    },
    BloatApp {
        id: "win.bloat.skype",
        package: "Microsoft.SkypeApp",
        winget_id: Some("9WZDNCRFJ364"),
        name: "Skype",
        summary: "Removes the bundled Skype app.",
    },
    BloatApp {
        id: "win.bloat.power-automate",
        package: "Microsoft.PowerAutomateDesktop",
        winget_id: Some("9NFTCH6J7FHV"),
        name: "Power Automate",
        summary: "Removes the Power Automate desktop app.",
    },
    BloatApp {
        id: "win.bloat.todo",
        package: "Microsoft.Todos",
        winget_id: Some("9NBLGGH5R558"),
        name: "Microsoft To Do",
        summary: "Removes the Microsoft To Do app.",
    },
    BloatApp {
        id: "win.bloat.mixed-reality",
        package: "Microsoft.MixedReality.Portal",
        winget_id: Some("9NG1H8B3ZC7M"),
        name: "Mixed Reality Portal",
        summary: "Removes the Mixed Reality Portal preview app.",
    },
    BloatApp {
        id: "win.bloat.print-3d",
        package: "Microsoft.Print3D",
        winget_id: None,
        name: "Print 3D",
        summary: "Removes the Print 3D app.",
    },
    BloatApp {
        id: "win.bloat.one-connect",
        package: "Microsoft.OneConnect",
        winget_id: None,
        name: "OneConnect",
        summary: "Removes the OneConnect mobile data app.",
    },
    BloatApp {
        id: "win.bloat.office-hub",
        package: "Microsoft.MicrosoftOfficeHub",
        winget_id: Some("9WZDNCRD29V9"),
        name: "Microsoft Office hub",
        summary: "Removes the Office hub that advertises Microsoft 365.",
    },
    BloatApp {
        id: "win.bloat.ai-hub",
        package: "Microsoft.Windows.AIHub",
        winget_id: None,
        name: "Windows AI Hub",
        summary: "Removes the Windows AI Hub preview app.",
    },
    BloatApp {
        id: "win.bloat.cortana",
        package: "Microsoft.549981C3F5F10",
        winget_id: None,
        name: "Cortana",
        summary: "Removes the legacy Cortana app.",
    },
    BloatApp {
        id: "win.bloat.xbox-app",
        package: "Microsoft.GamingApp",
        winget_id: Some("9MV0B5HZVK9Z"),
        name: "Xbox app",
        summary: "Removes the bundled Xbox PC gaming app.",
    },
    BloatApp {
        id: "win.bloat.xbox-game-bar",
        package: "Microsoft.XboxGamingOverlay",
        winget_id: Some("9NZKPSTSNW4P"),
        name: "Xbox Game Bar",
        summary: "Removes the Xbox Game Bar overlay app.",
    },
    BloatApp {
        id: "win.bloat.xbox-speech",
        package: "Microsoft.XboxSpeechToTextOverlay",
        winget_id: None,
        name: "Xbox Speech To Text Overlay",
        summary: "Removes the Xbox Speech To Text Overlay component.",
    },
    BloatApp {
        id: "win.bloat.your-phone",
        package: "Microsoft.YourPhone",
        winget_id: Some("9NMPJ99VJBWV"),
        name: "Phone Link",
        summary: "Removes the Phone Link companion app.",
    },
    BloatApp {
        id: "win.bloat.people",
        package: "Microsoft.People",
        winget_id: None,
        name: "Microsoft People",
        summary: "Removes the legacy Microsoft People contacts app.",
    },
    BloatApp {
        id: "win.bloat.zune-video",
        package: "Microsoft.ZuneVideo",
        winget_id: Some("9WZDNCRFJ3P2"),
        name: "Movies & TV",
        summary: "Removes the bundled Movies & TV app.",
    },
    BloatApp {
        id: "win.bloat.zune-music",
        package: "Microsoft.ZuneMusic",
        winget_id: Some("9WZDNCRFJ3PT"),
        name: "Media Player",
        summary: "Removes the bundled Windows Media Player / Groove app.",
    },
    BloatApp {
        id: "win.bloat.sound-recorder",
        package: "Microsoft.WindowsSoundRecorder",
        winget_id: Some("9WZDNCRFHWKN"),
        name: "Sound Recorder",
        summary: "Removes the bundled Sound Recorder app.",
    },
    BloatApp {
        id: "win.bloat.alarms",
        package: "Microsoft.WindowsAlarms",
        winget_id: Some("9WZDNCRFJ3PR"),
        name: "Clock",
        summary: "Removes the bundled Alarms & Clock app.",
    },
    BloatApp {
        id: "win.bloat.sticky-notes",
        package: "Microsoft.MicrosoftStickyNotes",
        winget_id: Some("9NBLGGH4QGHW"),
        name: "Sticky Notes",
        summary: "Removes the bundled Sticky Notes app.",
    },
    BloatApp {
        id: "win.bloat.mail-calendar",
        package: "Microsoft.WindowsCommunicationsApps",
        winget_id: None,
        name: "Mail and Calendar",
        summary: "Removes the legacy Mail and Calendar app.",
    },
    BloatApp {
        id: "win.bloat.outlook-new",
        package: "Microsoft.OutlookForWindows",
        winget_id: Some("9NRX63209R7B"),
        name: "Outlook (new)",
        summary: "Removes the web-based Outlook for Windows app.",
    },
];

fn scheduled_task_tweaks() -> Vec<(String, String, &'static str)> {
    [
        (
            "\\Microsoft\\Windows\\Application Experience\\",
            "Microsoft Compatibility Appraiser",
            "Compatibility Appraiser task",
        ),
        (
            "\\Microsoft\\Windows\\Application Experience\\",
            "ProgramDataUpdater",
            "Program Data Updater task",
        ),
        (
            "\\Microsoft\\Windows\\Customer Experience Improvement Program\\",
            "Consolidator",
            "CEIP Consolidator task",
        ),
        (
            "\\Microsoft\\Windows\\Customer Experience Improvement Program\\",
            "UsbCeip",
            "USB CEIP telemetry task",
        ),
        (
            "\\Microsoft\\Windows\\DiskDiagnostic\\",
            "Microsoft-Windows-DiskDiagnosticDataCollector",
            "Disk Diagnostic Data Collector task",
        ),
        (
            "\\Microsoft\\Windows\\Autochk\\",
            "Proxy",
            "Autochk Proxy telemetry task",
        ),
        (
            "\\Microsoft\\Windows\\Windows Error Reporting\\",
            "QueueReporting",
            "Windows Error Reporting queue task",
        ),
    ]
    .iter()
    .map(|(path, name, label)| (path.to_string(), name.to_string(), *label))
    .collect()
}

pub fn catalog() -> Catalog {
    let mut tweaks = Vec::new();

    for app in BLOAT_APPS {
        let mut item = tweak!(
            app.id,
            "bloatware",
            app.name,
            app.summary,
            format!(
                "Removes {} for the current Windows account. The package is uninstalled with the system Appx tools; the app is not deleted from disk for every account. DustBunny stores the package location first so it can try to restore the app later.",
                app.name
            ),
            "One less preinstalled app, Start menu tile, and background updater.",
            "The app is unavailable to this account until it is restored. Microsoft Store can reinstall it if DustBunny cannot re-register the saved package.",
            Risk::Medium,
            None,
            Restart::None,
            appx(app.package, app.winget_id)
        );
        item.consent_required = true;
        tweaks.push(item);
    }

    // Telemetry and diagnostics
    tweaks.push(tweak!(
        "win.telemetry.diagnostic-data",
        "telemetry",
        "Optional diagnostic data",
        "Sets Windows diagnostic data to the minimum level allowed by policy.",
        "Windows normally sends optional diagnostic data to Microsoft. This policy sets the level to the minimum Windows 11 permits. Required data and security telemetry still work.",
        "Less device and usage data leaves the PC.",
        "On an Insider build, optional diagnostic data may be required for updates. Windows Update itself is not changed.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::Restart,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\Microsoft\\Windows\\DataCollection",
            "AllowTelemetry",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.telemetry.advertising-id",
        "telemetry",
        "Advertising ID",
        "Turns off the advertising identifier used for relevant ads.",
        "Apps can request an advertising identifier to personalize ads. Turning it off stops that identifier from being used for cross-app targeting.",
        "Less ad personalization.",
        "Apps that rely on the advertising ID show less relevant ads.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo",
            "Enabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.telemetry.tailored-experiences",
        "telemetry",
        "Tailored experiences",
        "Stops Windows from using diagnostic data to tailor tips and recommendations.",
        "Tailored experiences uses diagnostic data to personalize suggestions across Windows. This sets the privacy preference off for the current user.",
        "Fewer personalized suggestions based on diagnostic data.",
        "Windows shows more generic tips and recommendations.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Privacy",
            "TailoredExperiencesWithDiagnosticDataEnabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.telemetry.feedback",
        "telemetry",
        "Feedback requests",
        "Stops Windows from asking for feedback and collecting feedback telemetry.",
        "Windows periodically asks for feedback. This clears the feedback frequency and removes the scheduling interval used by the feedback service.",
        "No automatic feedback prompts.",
        "You can still send feedback from the Feedback Hub if it is installed.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![
            set_dword(HKCU, "SOFTWARE\\Microsoft\\Siuf\\Rules", "NumberOfSIUFInPeriod", 0),
            delete_value(HKCU, "SOFTWARE\\Microsoft\\Siuf\\Rules", "PeriodInNanoSeconds"),
        ])
    ));
    tweaks.push(tweak!(
        "win.telemetry.activity-history",
        "telemetry",
        "Activity history",
        "Stops Windows from publishing user activities.",
        "Activity history lets Windows and apps build a timeline from what you open. This policy stops activities from being published to the local account.",
        "Less usage history on this PC.",
        "Timeline and cross-device resume have no new activity to use.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::Restart,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\Microsoft\\Windows\\System",
            "PublishUserActivities",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.telemetry.app-launch-tracking",
        "telemetry",
        "App launch tracking",
        "Stops Windows from tracking app launches to improve Start and search.",
        "Windows records which apps you launch so it can improve Start and search ordering. This turns that tracking off.",
        "Start and search no longer learn from launches.",
        "Frequently used apps may not rise to the top automatically.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            EXPLORER_ADVANCED,
            "Start_TrackProgs",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.telemetry.inking-personalization",
        "telemetry",
        "Inking and typing personalization",
        "Stops the collection of ink and typing data for personalization.",
        "Windows can collect handwriting and typing samples to improve recognition. This disables the collection and the contact harvesting used by the personalization dictionary.",
        "Less handwriting and typing data stored on the PC.",
        "Handwriting recognition stays generic and may learn more slowly.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![
            set_dword(
                HKCU,
                INPUT_PERSONALIZATION,
                "RestrictImplicitInkCollection",
                1,
            ),
            set_dword(
                HKCU,
                INPUT_PERSONALIZATION,
                "RestrictImplicitTextCollection",
                1,
            ),
            set_dword(
                HKCU,
                "Software\\Microsoft\\InputPersonalization\\TrainedDataStore",
                "HarvestContacts",
                0,
            ),
            set_dword(
                HKCU,
                "Software\\Microsoft\\Personalization\\Settings",
                "AcceptedPrivacyPolicy",
                0,
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.telemetry.online-speech",
        "telemetry",
        "Online speech recognition",
        "Turns off online speech recognition for the current user.",
        "Online speech recognition sends voice samples to Microsoft for recognition. Turning it off keeps speech processing on the device where that is supported.",
        "Less voice data sent to Microsoft.",
        "Some dictation and voice features may be less accurate or unavailable.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Speech_OneCore\\Settings\\OnlineSpeechPrivacy",
            "HasAccepted",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.telemetry.edge-reporting",
        "telemetry",
        "Edge diagnostic reporting",
        "Stops Microsoft Edge from sending diagnostic and personalization reports.",
        "Edge has its own diagnostic and personalization reporting. This sets both policies off without changing the browser's security features.",
        "Less browsing diagnostics from Edge.",
        "Edge suggestions are less personalized.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![
            set_dword(HKLM, POLICIES_EDGE, "PersonalizationReportingEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "DiagnosticData", 0),
        ])
    ));
    for (path, name, label) in scheduled_task_tweaks() {
        let id = format!(
            "win.telemetry.task.{}",
            name.to_ascii_lowercase().replace(' ', "-")
        );
        tweaks.push(tweak!(
            id,
            "telemetry",
            label,
            format!("Disables the {name} scheduled task."),
            format!(
                "The {name} task collects compatibility or usage telemetry for Windows. This turns its schedule off and leaves the task definition in place, so it can be enabled again exactly as it was."
            ),
            "One less periodic telemetry job.",
            "Compatibility or diagnostic reports stop updating. The task is not deleted.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            scheduled_task(&path, &name)
        ));
    }

    // Copilot and AI
    tweaks.push(tweak!(
        "win.ai.copilot",
        "copilot_ai",
        "Windows Copilot",
        "Turns off Copilot and hides its taskbar button.",
        "The Copilot policy disables the Windows Copilot integration for the current user and the machine, and the taskbar preference removes its button.",
        "No Copilot entry point and less AI background work.",
        "Copilot features are unavailable until the policy is removed.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::Restart,
        registry(vec![
            set_dword(
                HKCU,
                "Software\\Policies\\Microsoft\\Windows\\WindowsCopilot",
                "TurnOffWindowsCopilot",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsCopilot",
                "TurnOffWindowsCopilot",
                1,
            ),
            set_dword(HKCU, EXPLORER_ADVANCED, "ShowCopilotButton", 0),
        ])
    ));
    tweaks.push(tweak!(
        "win.ai.recall",
        "copilot_ai",
        "Recall snapshots",
        "Turns off Recall and stops it from saving screenshots.",
        "Recall stores snapshots of activity so it can answer questions about the past. This disables AI data analysis, Recall enrollment, and snapshot saving.",
        "No Recall snapshot history is created.",
        "Recall cannot be enabled until the policy is removed.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::Restart,
        registry(vec![
            set_dword(
                HKCU,
                "Software\\Policies\\Microsoft\\Windows\\WindowsAI",
                "DisableAIDataAnalysis",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI",
                "DisableAIDataAnalysis",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI",
                "AllowRecallEnablement",
                0,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI",
                "TurnOffSavingSnapshots",
                1,
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.ai.click-to-do",
        "copilot_ai",
        "Click to Do",
        "Turns off the Click to Do AI action overlay.",
        "Click to Do suggests AI actions for selected text and images. This policy disables it for the current user and the machine.",
        "No AI action overlay on selection.",
        "Click to Do suggestions are unavailable.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::Restart,
        registry(vec![
            set_dword(
                HKCU,
                "Software\\Policies\\Microsoft\\Windows\\WindowsAI",
                "DisableClickToDo",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsAI",
                "DisableClickToDo",
                1,
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.ai.edge-features",
        "copilot_ai",
        "AI features in Edge",
        "Turns off Copilot, the sidebar, compose, and AI history search in Edge.",
        "Edge exposes several AI entry points. These policies turn off Copilot page context, the sidebar, inline compose, AI history search, and related new-tab AI features while leaving normal browsing and security intact.",
        "A quieter browser with no AI sidebar.",
        "Edge AI features are unavailable until the policies are removed.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::Explorer,
        registry(vec![
            set_dword(HKLM, POLICIES_EDGE, "CopilotCDPPageContext", 0),
            set_dword(HKLM, POLICIES_EDGE, "CopilotPageContext", 0),
            set_dword(HKLM, POLICIES_EDGE, "HubsSidebarEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "Microsoft365CopilotChatIconEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "EdgeEntraCopilotPageContext", 0),
            set_dword(HKLM, POLICIES_EDGE, "EdgeHistoryAISearchEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "ComposeInlineEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "GenAILocalFoundationalModelSettings", 1),
            set_dword(HKLM, POLICIES_EDGE, "NewTabPageBingChatEnabled", 0),
        ])
    ));
    tweaks.push(tweak!(
        "win.ai.paint",
        "copilot_ai",
        "AI features in Paint",
        "Turns off Cocreator, generative fill, image creator, and background removal in Paint.",
        "Paint's AI tools are controlled by machine policy. These values disable the generative features while leaving ordinary drawing and editing available.",
        "No generative AI tools in Paint.",
        "Paint's AI buttons are unavailable.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::None,
        registry(vec![
            set_dword(
                HKLM,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Paint",
                "DisableCocreator",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Paint",
                "DisableGenerativeFill",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Paint",
                "DisableImageCreator",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Paint",
                "DisableGenerativeErase",
                1,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Paint",
                "DisableRemoveBackground",
                1,
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.ai.notepad",
        "copilot_ai",
        "AI features in Notepad",
        "Turns off the AI writing features in Notepad.",
        "Notepad exposes AI writing tools. This policy turns them off without changing the editor itself.",
        "A plain text editor with no AI prompts.",
        "Notepad's AI features are unavailable.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::None,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\WindowsNotepad",
            "DisableAIFeatures",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.ai.service",
        "copilot_ai",
        "AI Fabric service auto-start",
        "Changes the Windows AI Fabric service to manual start.",
        "WSAIFabricSvc supports AI features. This changes its start mode to manual so it only runs when something asks for it. The service is not disabled.",
        "The service stops starting with Windows.",
        "AI features that need the service start it on demand.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::Restart,
        service("WSAIFabricSvc", 3)
    ));

    tweaks.push(tweak!(
        "win.background.diagtrack",
        "background",
        "Connected User Experiences and Telemetry",
        "Changes the telemetry service to manual start.",
        "DiagTrack runs Windows diagnostic and telemetry collection. This changes its start mode to manual, so it only runs when something asks for it. Windows Update and Defender are separate services and are not touched.",
        "The telemetry service stops starting with Windows.",
        "Some diagnostic experiences stop running in the background until the service is started again.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::Restart,
        service("DiagTrack", 3)
    ));
    tweaks.push(tweak!(
        "win.background.maps-broker",
        "background",
        "Maps Broker",
        "Changes the Maps Broker service to manual start.",
        "MapsBroker supports offline maps and map data for Windows apps. Manual start keeps it out of the boot path while letting Maps start it on demand.",
        "Less work at sign-in.",
        "The Maps app may take slightly longer to load its map data.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::None,
        service("MapsBroker", 3)
    ));

    // Ads, recommendations, and suggestions
    tweaks.push(tweak!(
        "win.ads.windows-suggestions",
        "ads",
        "Tips and suggested content",
        "Turns off tips, tricks, suggestions, and suggested app installations across Windows.",
        "Windows shows suggestions during setup, in Start, in Settings, and as notifications. This turns those content-delivery switches off and stops silent installation of suggested apps.",
        "Fewer ads and suggestions throughout Windows.",
        "You will not see suggested tips or app recommendations. Nothing essential is removed.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-310093Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-338388Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SystemPaneSuggestionsEnabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-338389Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SoftLandingEnabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-338393Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-353694Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-353696Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-353698Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "SilentInstalledAppsEnabled", 0),
            set_dword(HKCU, EXPLORER_ADVANCED, "Start_IrisRecommendations", 0),
            set_dword(
                HKCU,
                "Software\\Microsoft\\Windows\\CurrentVersion\\SystemSettings\\AccountNotifications",
                "EnableAccountNotifications",
                0,
            ),
            set_dword(
                HKCU,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\UserProfileEngagement",
                "ScoobeSystemSettingEnabled",
                0,
            ),
            set_dword(HKCU, EXPLORER_ADVANCED, "ShowSyncProviderNotifications", 0),
            set_dword(HKCU, EXPLORER_ADVANCED, "Start_AccountNotifications", 0),
            set_dword(HKCU, "Software\\Microsoft\\Windows\\CurrentVersion\\Mobility", "OptedIn", 0),
        ])
    ));
    tweaks.push(tweak!(
        "win.ads.lock-screen-tips",
        "ads",
        "Lock screen tips",
        "Turns off lock screen tips, fun facts, and rotating suggestions.",
        "The lock screen can rotate promotional content and tips. These values stop that rotation for the current user.",
        "A plain lock screen.",
        "You lose rotating lock screen suggestions.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![
            set_dword(HKCU, CONTENT_DELIVERY, "SubscribedContent-338387Enabled", 0),
            set_dword(HKCU, CONTENT_DELIVERY, "RotatingLockScreenOverlayEnabled", 0),
        ])
    ));
    tweaks.push(tweak!(
        "win.ads.settings-365",
        "ads",
        "Microsoft 365 ads in Settings",
        "Stops account and Microsoft 365 promotions from appearing on the Settings home page.",
        "Settings can show account-related promotions. This policy hides that consumer account content.",
        "A Settings page without promotional cards.",
        "Microsoft 365 account offers are not shown in Settings.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKLM,
            POLICIES_CLOUD,
            "DisableConsumerAccountStateContent",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.ads.start-recommendations",
        "ads",
        "Start recommendations",
        "Hides the recommended section in Start.",
        "The recommended section surfaces recent and suggested items. This policy hides it for the current user.",
        "A Start menu without recommendations.",
        "You no longer see recommended apps and files in Start.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            POLICIES_EXPLORER,
            "HideRecommendedSection",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.ads.edge-ads",
        "ads",
        "Edge ads and recommendations",
        "Turns off Edge recommendations, shopping prompts, sponsored links, and feedback requests.",
        "Edge has several promotional surfaces in the new tab page, shopping, and the sidebar. These policies turn them off while leaving the browser and its security features intact.",
        "A cleaner new tab page and fewer shopping prompts.",
        "Some Edge recommendations and shopping features are unavailable.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::None,
        registry(vec![
            set_dword(HKLM, POLICIES_EDGE, "NewTabPageContentEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "NewTabPageHideDefaultTopSites", 1),
            set_dword(HKLM, POLICIES_EDGE, "EdgeShoppingAssistantEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "TabServicesEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "AlternateErrorPagesEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "UserFeedbackAllowed", 0),
            set_dword(HKLM, POLICIES_EDGE, "ShowRecommendationsEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "WalletDonationEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "HideFirstRunExperience", 1),
            set_dword(HKLM, POLICIES_EDGE, "DefaultBrowserSettingEnabled", 0),
            set_dword(HKLM, POLICIES_EDGE, "DefaultBrowserSettingsCampaignEnabled", 0),
            set_dword(
                HKLM,
                POLICIES_EDGE,
                "SpotlightExperiencesAndRecommendationsEnabled",
                0,
            ),
            set_dword(HKLM, POLICIES_EDGE, "ShowAcrobatSubscriptionButton", 0),
        ])
    ));
    tweaks.push(tweak!(
        "win.ads.settings-home",
        "ads",
        "Settings home page",
        "Hides the Settings home page.",
        "The Settings home page is largely promotional. This policy hides it and opens Settings directly to its categories.",
        "Settings opens on a useful category instead of promotions.",
        "The Settings home page is unavailable.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::None,
        registry(vec![set_string(
            HKLM,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer",
            "SettingsPageVisibility",
            "hide:home",
        )])
    ));
    tweaks.push(tweak!(
        "win.ads.desktop-spotlight",
        "ads",
        "Desktop Spotlight",
        "Turns off Windows Spotlight content on the desktop.",
        "Desktop Spotlight rotates promotional images and tips. This policy stops the collection and removes the desktop icon preference for it.",
        "No rotating Spotlight content on the desktop.",
        "You lose desktop Spotlight images and tips.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::Explorer,
        registry(vec![
            set_dword(
                HKCU,
                "Software\\Policies\\Microsoft\\Windows\\CloudContent",
                "DisableSpotlightCollectionOnDesktop",
                1,
            ),
            delete_value(
                HKCU,
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel",
                "{2cc5ca98-6485-489a-920e-b3e88a6ccce3}",
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.ads.backup-reminder",
        "ads",
        "Windows Backup reminders",
        "Stops Windows Backup reminder notifications.",
        "Windows can remind you to back up with Microsoft OneDrive. This turns that notification channel off.",
        "No backup reminder popups.",
        "You will not be reminded about Windows Backup by notification.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings\\Windows.SystemToast.BackupReminder",
            "Enabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.ads.suggested-notifications",
        "ads",
        "Suggested app notifications",
        "Stops notifications that advertise suggested apps and Microsoft services.",
        "Windows uses this notification channel for suggestions. Turning it off stops those promotional toasts.",
        "No promotional app notifications.",
        "You will not receive suggested-app toasts.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings\\Windows.SystemToast.Suggested",
            "Enabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.ads.search-bing",
        "ads",
        "Search suggestions and Cortana",
        "Turns off Bing suggestions and Cortana in Windows search.",
        "Windows search can query the web and show Cortana content. These policies keep search local to the PC.",
        "Local search without web suggestions.",
        "Web results and Cortana content are not shown in search.",
        Risk::Low,
        Some(PresetTier::Essential),
        Restart::Explorer,
        registry(vec![
            set_dword(
                HKCU,
                "Software\\Policies\\Microsoft\\Windows\\Explorer",
                "DisableSearchBoxSuggestions",
                1,
            ),
            set_dword(HKLM, POLICIES_WINDOWS_SEARCH, "AllowCortana", 0),
            set_dword(HKLM, POLICIES_WINDOWS_SEARCH, "CortanaConsent", 0),
        ])
    ));

    // Start Menu and taskbar customization
    tweaks.push(tweak!(
        "win.start.taskbar-left",
        "start_taskbar",
        "Left-aligned taskbar",
        "Aligns taskbar icons to the left.",
        "Windows 11 centers taskbar icons by default. This changes the user preference to left alignment.",
        "A taskbar layout familiar from earlier Windows versions.",
        "The centered layout is turned off.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_dword(HKCU, EXPLORER_ADVANCED, "TaskbarAl", 0)])
    ));
    tweaks.push(tweak!(
        "win.start.hide-search",
        "start_taskbar",
        "Hide taskbar search box",
        "Hides the search box from the taskbar.",
        "The taskbar search box takes space even when you rarely click it. This sets the taskbar search mode to hidden; the Start menu search remains available.",
        "More room for app buttons.",
        "The taskbar search box is not shown. Press the Windows key and type to search.",
        Risk::Low,
        Some(PresetTier::Aggressive),
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Search",
            "SearchboxTaskbarMode",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.hide-taskview",
        "start_taskbar",
        "Hide Task View button",
        "Hides the Task View button from the taskbar.",
        "Task View is still available with the keyboard shortcut. This only removes its taskbar button.",
        "A cleaner taskbar.",
        "The Task View button is no longer visible.",
        Risk::Low,
        Some(PresetTier::Aggressive),
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            EXPLORER_ADVANCED,
            "ShowTaskViewButton",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.hide-chat",
        "start_taskbar",
        "Hide chat from taskbar",
        "Hides the chat/Meet Now button.",
        "The chat button opens a consumer messaging integration. This removes it from the taskbar without uninstalling anything.",
        "One less taskbar button.",
        "The chat button is not shown.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::Explorer,
        registry(vec![set_dword(HKCU, EXPLORER_ADVANCED, "TaskbarMn", 0)])
    ));
    tweaks.push(tweak!(
        "win.start.hide-widgets",
        "start_taskbar",
        "Hide widgets button",
        "Hides the widgets button from the taskbar.",
        "The widgets button opens a feed of news and suggestions. This removes the button while leaving the underlying feature installed.",
        "A cleaner taskbar and no accidental widget feed.",
        "The widgets button is not shown. The widgets panel can still be opened another way.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::Explorer,
        registry(vec![set_dword(HKCU, EXPLORER_ADVANCED, "TaskbarDa", 0)])
    ));
    tweaks.push(tweak!(
        "win.start.end-task",
        "start_taskbar",
        "End Task in taskbar menu",
        "Adds End Task to the taskbar right-click menu.",
        "The End Task command lets you close a hung app from its taskbar button. It is a convenience setting and does not change how apps run.",
        "A faster way to close a hung app.",
        "The taskbar menu has one more command.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\\TaskbarDeveloperSettings",
            "TaskbarEndTask",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.last-active-click",
        "start_taskbar",
        "Last active click",
        "Makes repeated taskbar clicks cycle through an app's windows.",
        "By default, clicking a grouped taskbar icon opens a window picker. This preference focuses the last active window and cycles on repeated clicks.",
        "Faster switching between open windows.",
        "The hover preview still works, but a click no longer opens the picker.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            EXPLORER_ADVANCED,
            "LastActiveClick",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.hide-all-apps",
        "start_taskbar",
        "Hide All Apps from Start",
        "Removes the All Apps list from Start.",
        "The All Apps list is a large part of the Start menu. This policy hides it; apps can still be launched from search, the taskbar, or the desktop.",
        "A smaller, simpler Start menu.",
        "The All Apps list is unavailable. Search still finds installed apps.",
        Risk::Medium,
        None,
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer",
            "NoStartMenuMorePrograms",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.phone-link",
        "start_taskbar",
        "Phone Link in Start",
        "Hides the Phone Link mobile-device panel in Start.",
        "Start can show a connected phone panel. This disables the companion integration for the current user.",
        "A Start menu without the phone panel.",
        "Phone Link suggestions do not appear in Start.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Start\\Companions\\Microsoft.YourPhone_8wekyb3d8bbwe",
            "IsEnabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.file-extensions",
        "start_taskbar",
        "Show file extensions",
        "Shows file extensions for known file types in File Explorer.",
        "File Explorer hides extensions for known types by default. Showing them makes file types explicit and helps avoid opening the wrong file.",
        "Clearer file names in Explorer.",
        "File names are slightly longer.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            EXPLORER_ADVANCED,
            "HideFileExt",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.hidden-files",
        "start_taskbar",
        "Show hidden files",
        "Shows hidden files and folders in File Explorer.",
        "Hidden files include configuration and application data. Showing them makes the file system more transparent.",
        "Hidden files are visible in Explorer.",
        "There are more entries to scan in folders. Protected operating-system files stay hidden by their own setting.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_dword(HKCU, EXPLORER_ADVANCED, "Hidden", 1)])
    ));
    tweaks.push(tweak!(
        "win.start.transparency",
        "start_taskbar",
        "Transparency effects",
        "Turns off window and taskbar transparency.",
        "Transparency effects cost a small amount of compositing work. Turning them off gives a more solid, flatter interface.",
        "A flatter interface with slightly less compositing.",
        "The visual style is less translucent.",
        Risk::Low,
        None,
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            THEMES_PERSONALIZE,
            "EnableTransparency",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.animations",
        "start_taskbar",
        "Window animations",
        "Turns off window animations and easing.",
        "Windows animates minimize, restore, and menu transitions. This preference makes those transitions immediate.",
        "Snappier window changes and less compositing work.",
        "Transitions are abrupt instead of animated.",
        Risk::Low,
        None,
        Restart::None,
        registry(vec![set_binary(
            HKCU,
            "Control Panel\\Desktop",
            "UserPreferencesMask",
            vec![0x90, 0x12, 0x07, 0x80, 0x10, 0x00, 0x00, 0x00],
        )])
    ));
    tweaks.push(tweak!(
        "win.start.sticky-keys",
        "start_taskbar",
        "Sticky Keys shortcut",
        "Turns off the five-press Sticky Keys shortcut.",
        "The shortcut can appear when a key is pressed repeatedly. This disables only the shortcut; Sticky Keys remains available in Accessibility settings.",
        "No accidental Sticky Keys prompt.",
        "The five-press shortcut no longer opens Sticky Keys.",
        Risk::Medium,
        None,
        Restart::LogOut,
        registry(vec![set_string(
            HKCU,
            "Control Panel\\Accessibility\\StickyKeys",
            "Flags",
            "506",
        )])
    ));
    tweaks.push(tweak!(
        "win.start.mouse-acceleration",
        "start_taskbar",
        "Enhance pointer precision",
        "Turns off mouse acceleration.",
        "Enhance pointer precision changes pointer speed based on movement. Turning it off gives a linear pointer response, which many people prefer for precise work.",
        "Consistent pointer movement.",
        "The pointer feels different until you adjust to it.",
        Risk::Low,
        None,
        Restart::None,
        registry(vec![
            set_string(HKCU, "Control Panel\\Mouse", "MouseSpeed", "0"),
            set_string(HKCU, "Control Panel\\Mouse", "MouseThreshold1", "0"),
            set_string(HKCU, "Control Panel\\Mouse", "MouseThreshold2", "0"),
        ])
    ));
    tweaks.push(tweak!(
        "win.start.window-snapping",
        "start_taskbar",
        "Window snapping",
        "Turns off dragging windows to the screen edges to snap them.",
        "Snapping arranges windows at the edges and corners. This turns the drag-to-snap behavior off.",
        "Windows stay where they are placed.",
        "Snap layouts are not triggered by dragging.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_string(
            HKCU,
            "Control Panel\\Desktop",
            "WindowArrangementActive",
            "0",
        )])
    ));
    tweaks.push(tweak!(
        "win.start.snap-assist",
        "start_taskbar",
        "Snap Assist",
        "Turns off Snap Assist suggestions after snapping a window.",
        "Snap Assist fills the other half of the screen with a window picker. Turning it off leaves the other side empty.",
        "Snapping does not open a window picker.",
        "You choose the second window yourself.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_dword(
            HKCU,
            EXPLORER_ADVANCED,
            "SnapAssist",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.start.snap-layouts",
        "start_taskbar",
        "Snap Layouts",
        "Turns off the snap layout flyout on the maximize button.",
        "Windows shows layout choices when you hover over maximize. This turns the flyout off.",
        "No layout popup over the maximize button.",
        "You arrange windows manually.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![
            set_dword(HKCU, EXPLORER_ADVANCED, "EnableSnapBar", 0),
            set_dword(HKCU, EXPLORER_ADVANCED, "EnableSnapAssistFlyout", 0),
        ])
    ));
    tweaks.push(tweak!(
        "win.start.classic-context-menu",
        "start_taskbar",
        "Classic right-click context menu",
        "Restores the full classic Explorer context menu on Windows 11.",
        "Windows 11 hides many shell actions behind 'Show more options'. Creating the classic CLSID override restores the full context menu immediately.",
        "Full right-click menu in one click.",
        "Replaces the compact Windows 11 context menu until restored.",
        Risk::Low,
        None,
        Restart::Explorer,
        registry(vec![set_string(
            HKCU,
            "Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32",
            "(Default)",
            "",
        )])
    ));

    // Privacy-related settings
    tweaks.push(tweak!(
        "win.privacy.location",
        "privacy",
        "Location services",
        "Turns off Windows location services and app access to location.",
        "This policy disables the Windows location service for all apps. It is a privacy choice, not a security control, and it is reversible.",
        "Apps cannot read your location.",
        "Maps, weather, and Find My Device location features stop working.",
        Risk::High,
        None,
        Restart::Restart,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\Microsoft\\Windows\\LocationAndSensors",
            "DisableLocation",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.privacy.find-my-device",
        "privacy",
        "Find My Device",
        "Turns off Find My Device location reporting.",
        "Find My Device periodically sends location data to Microsoft so a lost PC can be located. Turning it off keeps location on the device.",
        "No device location reporting to Microsoft.",
        "You cannot locate this PC with Find My Device.",
        Risk::High,
        None,
        Restart::Restart,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\Microsoft\\FindMyDevice",
            "AllowFindMyDevice",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.privacy.notifications",
        "privacy",
        "System notifications",
        "Turns off Windows system and app notification toasts.",
        "This disables the notification channel for the current user. It can hide important alerts as well as promotional ones.",
        "No notification popups.",
        "All app and system toast notifications are hidden until it is turned back on.",
        Risk::Medium,
        None,
        Restart::LogOut,
        registry(vec![set_dword(
            HKCU,
            "Software\\Microsoft\\Windows\\CurrentVersion\\PushNotifications",
            "ToastEnabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.privacy.modern-standby-networking",
        "privacy",
        "Modern Standby networking",
        "Turns off network connectivity during Modern Standby.",
        "Some laptops keep networking active while asleep. This power policy disables it to reduce battery drain and background traffic.",
        "Less battery use and network activity during sleep.",
        "Downloads and syncing pause while the PC sleeps.",
        Risk::Medium,
        Some(PresetTier::Aggressive),
        Restart::Restart,
        registry(vec![
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Power\\PowerSettings\\f15576e8-98b7-4186-b944-eafa664402d9",
                "ACSettingIndex",
                0,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Power\\PowerSettings\\f15576e8-98b7-4186-b944-eafa664402d9",
                "DCSettingIndex",
                0,
            ),
        ])
    ));

    // Unnecessary Windows features
    tweaks.push(tweak!(
        "win.features.game-dvr",
        "windows_features",
        "Game DVR recording",
        "Turns off background game recording and the Game DVR policy.",
        "Game DVR records gameplay in the background. Turning it off removes that capture overhead while leaving games playable.",
        "Less background capture work.",
        "Game clips and recordings are unavailable until it is turned back on.",
        Risk::Medium,
        Some(PresetTier::Balanced),
        Restart::LogOut,
        registry(vec![
            set_dword(HKCU, "System\\GameConfigStore", "GameDVR_Enabled", 0),
            set_dword(
                HKCU,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\GameDVR",
                "AppCaptureEnabled",
                0,
            ),
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\GameDVR",
                "AllowGameDVR",
                0,
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.features.game-bar-controller",
        "windows_features",
        "Game Bar controller shortcut",
        "Stops the Xbox controller guide button from opening Game Bar.",
        "The guide button can open Game Bar over a game. This turns that shortcut off for the current user.",
        "No accidental Game Bar overlay from a controller.",
        "The controller guide button no longer opens Game Bar.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::LogOut,
        registry(vec![set_dword(
            HKCU,
            "SOFTWARE\\Microsoft\\GameBar",
            "UseNexusForGameBarEnabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.features.storage-sense",
        "windows_features",
        "Storage Sense",
        "Turns off automatic Storage Sense cleanup.",
        "Storage Sense deletes temporary files on a schedule. Turning it off gives you full control over cleanup, but temporary data can accumulate.",
        "Cleanup only happens when you choose it.",
        "Temporary files may grow until you clean them up.",
        Risk::Medium,
        Some(PresetTier::Aggressive),
        Restart::None,
        registry(vec![set_dword(
            HKCU,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\StorageSense\\Parameters\\StoragePolicy",
            "01",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.features.fast-startup",
        "windows_features",
        "Fast Startup",
        "Turns off Fast Startup so shutdown performs a full shutdown.",
        "Fast Startup keeps a hibernation image for faster boots. Turning it off makes shutdown and restart behave like a complete power cycle.",
        "A clean boot state and fewer stale driver states.",
        "Boot may take a little longer.",
        Risk::Medium,
        Some(PresetTier::Aggressive),
        Restart::Restart,
        registry(vec![set_dword(
            HKLM,
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power",
            "HiberbootEnabled",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.features.device-metadata",
        "windows_features",
        "Automatic device app downloads",
        "Stops Windows from downloading apps associated with connected devices.",
        "Windows can fetch companion apps for monitors, printers, and other devices. This policy prevents those automatic downloads.",
        "No surprise companion apps.",
        "You install device software yourself when needed.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::None,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\Microsoft\\Windows\\Device Metadata",
            "PreventDeviceMetadataFromNetwork",
            1,
        )])
    ));
    tweaks.push(tweak!(
        "win.features.delivery-optimization",
        "windows_features",
        "Delivery Optimization",
        "Stops sharing downloaded updates with other PCs.",
        "Delivery Optimization uses peer-to-peer sharing for updates. This policy limits downloads to the local device.",
        "Less upload traffic to other PCs.",
        "Updates download only from Microsoft's servers.",
        Risk::Low,
        Some(PresetTier::Balanced),
        Restart::None,
        registry(vec![set_dword(
            HKLM,
            "SOFTWARE\\Policies\\Microsoft\\Windows\\DeliveryOptimization",
            "DODownloadMode",
            0,
        )])
    ));
    tweaks.push(tweak!(
        "win.features.onedrive-sync",
        "windows_features",
        "OneDrive integration",
        "Disables OneDrive file sync policy and hides OneDrive from Explorer's sidebar.",
        "Stops Windows from syncing files with OneDrive by policy and unpins the OneDrive entry from File Explorer's navigation pane without deleting local files.",
        "No background OneDrive syncing or Explorer sidebar clutter.",
        "OneDrive cloud sync stops working until this change is restored.",
        Risk::High,
        None,
        Restart::LogOut,
        registry(vec![
            set_dword(
                HKLM,
                "SOFTWARE\\Policies\\Microsoft\\Windows\\OneDrive",
                "DisableFileSyncNGSC",
                1,
            ),
            set_dword(
                HKCU,
                "Software\\Classes\\CLSID\\{018D5C66-4533-4307-9B53-224DE2ED1FE6}",
                "System.IsPinnedToNameSpaceTree",
                0,
            ),
        ])
    ));
    tweaks.push(tweak!(
        "win.features.power-plan-high-performance",
        "windows_features",
        "High Performance power plan",
        "Switches Windows to the High Performance power plan.",
        "Activates the built-in High Performance power scheme with powercfg and stores your previous scheme GUID so restoring returns to the exact prior plan.",
        "More responsive CPU frequency scaling on plugged-in desktops and workstations.",
        "Uses more battery power on laptops until restored.",
        Risk::Low,
        None,
        Restart::None,
        power_plan("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")
    ));

    for tweak in &mut tweaks {
        if tweak.risk == Risk::High {
            tweak.consent_required = true;
        }
        match tweak.id.as_str() {
            "win.start.taskbar-left"
            | "win.start.widgets"
            | "win.start.hide-chat"
            | "win.start.snap-layouts"
            | "win.start.classic-context-menu"
            | "win.bloat.clipchamp"
            | "win.bloat.teams-consumer"
            | "win.bloat.ai-hub" => tweak.min_version = Some(22000),
            "win.ai.copilot"
            | "win.ai.edge-features"
            | "win.ai.paint"
            | "win.ai.notepad"
            | "win.ai.service"
            | "win.ads.start-recommendations"
            | "win.start.hide-all-apps"
            | "win.start.phone-link" => tweak.min_version = Some(22621),
            "win.ai.recall" | "win.ai.click-to-do" => {
                tweak.min_version = Some(26100);
            }
            "win.start.end-task" => tweak.min_version = Some(22631),
            _ => {}
        }
        if tweak.id == "win.start.hide-chat" {
            tweak.max_version = Some(22621);
        }
        if matches!(
            tweak.id.as_str(),
            "win.start.taskbar-left"
                | "win.start.end-task"
                | "win.start.last-active-click"
                | "win.start.file-extensions"
                | "win.start.hidden-files"
                | "win.start.classic-context-menu"
                | "win.features.power-plan-high-performance"
        ) {
            tweak.apply_enables = true;
        }
    }

    finalize(
        TargetPlatform::Windows,
        vec![
            category(
                "bloatware",
                "Preinstalled applications",
                "Apps Windows installs for new accounts. Each removal is opt-in.",
            ),
            category(
                "telemetry",
                "Telemetry and diagnostics",
                "Diagnostic data, feedback, activity history, and telemetry tasks.",
            ),
            category(
                "copilot_ai",
                "Copilot and AI features",
                "Copilot, Recall, Click to Do, and AI features in bundled apps.",
            ),
            category(
                "background",
                "Background applications and services",
                "Background services and scheduled work that is not needed every day.",
            ),
            category(
                "startup",
                "Startup applications",
                "Entries that launch automatically when you sign in.",
            ),
            category(
                "ads",
                "Ads, recommendations, and suggestions",
                "Tips, promotions, suggested content, and search suggestions.",
            ),
            category(
                "start_taskbar",
                "Start Menu and taskbar",
                "Layout and visibility preferences for Start, the taskbar, and Explorer.",
            ),
            category(
                "privacy",
                "Privacy-related settings",
                "Location, notifications, and sleep networking choices.",
            ),
            category(
                "windows_features",
                "Unnecessary Windows features",
                "Optional features that add background work without being essential.",
            ),
        ],
        tweaks,
    )
}
