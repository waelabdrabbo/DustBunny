//! The macOS catalog.
//!
//! Every entry is a launchd job that exists in the system's own plist
//! directories, plus a small number of user defaults and the Spotlight index.
//! Labels that only work with System Integrity Protection disabled are
//! deliberately omitted: DustBunny never asks anyone to turn SIP off.

use super::catalog::{
    category, defaults, defaults_typed, finalize, launchd, spotlight_index, tweak,
};
use super::types::{Catalog, DefaultsValue, PresetTier, Restart, Risk, TargetPlatform};

pub fn catalog() -> Catalog {
    let mut tweaks = vec![
        // Telemetry and diagnostics
        tweak!(
            "mac.telemetry.diagnosticd",
            "telemetry",
            "Apple diagnostics daemon",
            "Stops the daemon that assembles and submits diagnostic reports.",
            "The diagnostics daemon collects crash and system reports for Apple. Turning it off keeps those reports on this computer. macOS and third-party apps keep working normally.",
            "Less diagnostic traffic leaves the Mac.",
            "Apple support cannot pull recent diagnostic reports automatically. You can still create one by hand when support asks.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.diagnosticd")
        ),
        tweak!(
            "mac.telemetry.diagnostic-services",
            "telemetry",
            "Diagnostic services",
            "Stops the helper that coordinates diagnostic submissions.",
            "This helper queues and delivers device diagnostics. Turning it off reduces background network and CPU work without changing how apps run.",
            "Quieter diagnostics in the background.",
            "No visible change in normal use. A manual support request may need the service turned back on.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.diagnosticservicesd")
        ),
        tweak!(
            "mac.telemetry.diagnostic-push",
            "telemetry",
            "Diagnostic push",
            "Stops the daemon that receives diagnostic collection requests.",
            "Diagnostic push lets Apple request extra logs from this Mac. With it off, those requests are not collected in the background.",
            "No unsolicited log collection.",
            "Apple support requests that depend on remote log collection will not complete.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.diagnosticspushd")
        ),
        tweak!(
            "mac.telemetry.metrickit",
            "telemetry",
            "App metrics reporting",
            "Stops MetricKit from forwarding app performance metrics to Apple.",
            "MetricKit gathers launch, hang, and energy metrics from apps. Keeping it off leaves those measurements local.",
            "Less telemetry about app use.",
            "Developers testing MetricKit on this Mac will not receive report payloads.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.metrickitd")
        ),
        tweak!(
            "mac.telemetry.ecosystem",
            "telemetry",
            "Ecosystem analytics",
            "Stops analytics that measure how Apple devices work together.",
            "This daemon reports ecosystem usage patterns. Turning it off removes a small background reporter.",
            "One less analytics process at login.",
            "No everyday effect. Apple's own usage dashboards will miss this device.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.ecosystemanalyticsd")
        ),
        tweak!(
            "mac.telemetry.reporter",
            "telemetry",
            "Diagnostics reporter",
            "Stops the reporter that sends diagnostics after a failure.",
            "The diagnostics reporter packages failures and submits them to Apple. Turning it off keeps crash data local.",
            "Failure reports stay on this computer.",
            "Apple cannot correlate a failure automatically. Other crash logs remain available locally.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.DiagnosticsReporter")
        ),
        tweak!(
            "mac.telemetry.installer-diagnostics",
            "telemetry",
            "Installer diagnostics",
            "Stops diagnostics from the installer.",
            "Installer diagnostics report update and package installation outcomes. Turning it off reduces reporting around installs.",
            "Quieter installation telemetry.",
            "Installer troubleshooting loses one automatic report source.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.InstallerDiagnostics.installerdiagd")
        ),
        tweak!(
            "mac.telemetry.installer-watcher",
            "telemetry",
            "Installer diagnostic watcher",
            "Stops the watcher that tracks installer diagnostic submissions.",
            "The watcher follows installer diagnostics in the background. With diagnostics off, it is not needed.",
            "No background watcher for installer reports.",
            "No visible effect outside installer diagnostics.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.InstallerDiagnostics.installerdiagwatcher")
        ),
        tweak!(
            "mac.telemetry.login-tracer",
            "telemetry",
            "Weekly login telemetry",
            "Stops the weekly login message tracer.",
            "This one-shot job records a weekly login summary for Apple. Turning it off removes a periodic telemetry task.",
            "No weekly login report.",
            "No effect on signing in or using the Mac.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.loginwindow.LWWeeklyMessageTracer")
        ),
        tweak!(
            "mac.telemetry.symptoms-agent",
            "telemetry",
            "Diagnostic symptoms agent",
            "Stops the distributed agent that reports network symptom data.",
            "The symptoms agent sends additional diagnostics about connection quality. Core networking is handled by the main symptoms daemon and is not touched.",
            "Less background network telemetry.",
            "Apple receives fewer connection-quality reports from this Mac.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.symptomsd.distributed-agent")
        ),
        tweak!(
            "mac.telemetry.usbc",
            "telemetry",
            "USB-C port telemetry",
            "Stops USB-C port usage telemetry.",
            "This daemon reports USB-C accessory and port events. Turning it off removes a hardware usage reporter.",
            "One less hardware telemetry process.",
            "No effect on charging, displays, or connected accessories.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.usbctelemetryd")
        ),
        tweak!(
            "mac.telemetry.system-stats-daily",
            "telemetry",
            "Daily system statistics",
            "Stops the daily system statistics reporter.",
            "This job summarizes daily system activity for Apple. Turning it off keeps the measurements local.",
            "No daily usage upload.",
            "No effect on Activity Monitor or battery statistics.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.systemstats.daily")
        ),
        tweak!(
            "mac.telemetry.system-stats-periodic",
            "telemetry",
            "Periodic performance snapshots",
            "Stops periodic microstackshot collection.",
            "Microstackshots sample system performance for telemetry. Turning it off removes a recurring sampling job.",
            "Less periodic CPU sampling.",
            "Apple's performance telemetry is less detailed for this Mac.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.systemstats.microstackshot_periodic")
        ),
        tweak!(
            "mac.telemetry.signpost",
            "telemetry",
            "Signpost performance reports",
            "Stops signpost performance telemetry.",
            "Signpost reporting collects performance intervals for diagnostics. Turning it off removes another background reporter.",
            "Less performance telemetry.",
            "Profiling tools that rely on signpost export may show less data.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.signpost.signpost_reporter")
        ),
        tweak!(
            "mac.telemetry.enhanced-logging",
            "telemetry",
            "Enhanced logging",
            "Stops enhanced logging used for managed-device diagnostics.",
            "Enhanced logging increases log collection for device management. On a personal Mac it is usually unnecessary.",
            "Less background log collection.",
            "A managed Mac may lose some remote diagnostic detail.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.enhancedloggingd")
        ),
        tweak!(
            "mac.telemetry.crash-reporter",
            "telemetry",
            "Automatic crash reports",
            "Stops the automatic crash report generator.",
            "The crash reporter prepares reports when an app or system process fails. Turning it off keeps crash data local and reduces reporting work.",
            "Crash data stays on this computer.",
            "Automatic crash submission stops. You can still inspect crash logs locally.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.ReportCrash")
        ),
        tweak!(
            "mac.telemetry.spindump-agent",
            "telemetry",
            "Hang diagnostics",
            "Stops the agent that captures hung-process reports.",
            "The spindump agent captures stack samples when an app stops responding. Turning it off avoids extra sampling during hangs.",
            "Less diagnostic overhead during a hang.",
            "A hang report will not be generated automatically; Activity Monitor still works.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.spindump_agent")
        ),
        tweak!(
            "mac.telemetry.spotlight-spindump",
            "telemetry",
            "Spotlight hang reports",
            "Stops Spotlight-specific spindump collection.",
            "This diagnostic captures stack samples from Spotlight indexing. It is separate from the index itself.",
            "No Spotlight diagnostic sampling.",
            "Search still works; only the automatic hang report is skipped.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.metadata.mds.spindump")
        ),
        tweak!(
            "mac.telemetry.beta-enrollment",
            "telemetry",
            "Beta program enrollment",
            "Stops the daemon that enrolls this Mac in Apple beta programs.",
            "Beta enrollment checks and reports beta eligibility. Turning it off removes a background enrollment service on a release Mac.",
            "No background beta checks.",
            "You must enroll in a beta through Apple's website if you decide to join one.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.betaenrollmentd")
        ),
        tweak!(
            "mac.telemetry.beta-agent",
            "telemetry",
            "Beta enrollment agent",
            "Stops the user agent that manages beta enrollment.",
            "The beta agent handles enrollment prompts and status. It is not needed on a Mac that stays on release builds.",
            "Fewer beta prompts in the background.",
            "Beta program status is not refreshed automatically.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.betaenrollmentagent")
        ),
        tweak!(
            "mac.telemetry.appleseed-feedback",
            "telemetry",
            "AppleSeed feedback helper",
            "Stops the AppleSeed feedback helper.",
            "AppleSeed collects feedback for prerelease software. On a release Mac it has nothing useful to do.",
            "No prerelease feedback helper at login.",
            "No effect unless this Mac is enrolled in AppleSeed.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.appleseed.fbahelperd")
        ),
        tweak!(
            "mac.telemetry.appleseed-usage",
            "telemetry",
            "AppleSeed usage reporting",
            "Stops AppleSeed usage reporting.",
            "This job reports prerelease usage for AppleSeed. It is unnecessary outside the program.",
            "One less prerelease telemetry job.",
            "No effect on a release installation.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.appleseed.seedusaged")
        ),
        tweak!(
            "mac.telemetry.sqlite",
            "telemetry",
            "Database telemetry",
            "Stops SQLite database telemetry on newer macOS releases.",
            "This background task reports aggregate database behaviour. Turning it off does not change how SQLite works for apps.",
            "Less low-level telemetry.",
            "No effect on app databases or file integrity.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.libsqlite3.dbtelemetryd")
        ),
        tweak!(
            "mac.telemetry.share-reporting",
            "telemetry",
            "Share reporting",
            "Stops the ShareReporting framework daemon on newer macOS releases.",
            "Share reporting records how the system share sheet is used. Turning it off removes a usage reporter.",
            "Less telemetry about sharing.",
            "No effect on AirDrop, Messages, or the share sheet itself.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            launchd("com.apple.sharereportingd")
        ),
        // Siri and Apple Intelligence
        tweak!(
            "mac.ai.siri-app-intents",
            "siri_ai",
            "Siri app intents",
            "Stops the orchestrator that runs Siri app actions.",
            "Siri app intents connect requests to actions inside apps. Turning it off removes a Siri background service when Siri is not used.",
            "Less Siri work in the background.",
            "Siri cannot run app actions. Apps still work when opened directly.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.siriappintentsd")
        ),
        tweak!(
            "mac.ai.assistant-service",
            "siri_ai",
            "Siri execution service",
            "Stops the Siri execution and flow service.",
            "The assistant service coordinates Siri requests and follow-up actions. Turning it off quiets Siri when you do not use it.",
            "Siri stops running background request flows.",
            "Siri voice requests and some Shortcuts actions stop until it is turned back on.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.assistant_service")
        ),
        tweak!(
            "mac.ai.siri-agent",
            "siri_ai",
            "Siri agent",
            "Stops the per-user Siri agent.",
            "The Siri agent keeps Siri ready for the current user. Turning it off removes a persistent helper from the login session.",
            "No Siri helper at login.",
            "Siri does not respond until the service is enabled again.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.Siri.agent")
        ),
        tweak!(
            "mac.ai.siri-voice-training",
            "siri_ai",
            "Siri voice training",
            "Stops the Siri voice training agent.",
            "This agent prepares Siri voice models in the background. It is not needed if Siri is off.",
            "Less CPU and disk work behind Siri.",
            "Voice model updates for Siri are deferred.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::None,
            launchd("com.apple.SiriTTSTrainingAgent")
        ),
        tweak!(
            "mac.ai.intelligence-context",
            "siri_ai",
            "Apple Intelligence context",
            "Stops the context runtime used by Apple Intelligence.",
            "The context runtime assembles on-device context for Apple Intelligence features. Turning it off reduces AI background work.",
            "Less memory and CPU reserved for Apple Intelligence.",
            "Writing Tools and other Apple Intelligence features may be unavailable.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.intelligencecontextd")
        ),
        tweak!(
            "mac.ai.ml-runtime",
            "siri_ai",
            "On-device ML runtime",
            "Stops the runtime used for local model evaluation.",
            "This runtime evaluates on-device models for Apple features. Keeping it off reduces idle ML work.",
            "Fewer model evaluations in the background.",
            "Some on-device intelligence features fall back or stop working.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.mlruntimed")
        ),
        tweak!(
            "mac.ai.natural-language",
            "siri_ai",
            "Natural language daemon",
            "Stops the NaturalLanguage framework daemon.",
            "The natural language daemon serves language analysis to system features. Turning it off reduces an always-on analysis service.",
            "Less background text analysis.",
            "Apps that request system language analysis may fall back to their own implementation.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.naturallanguaged")
        ),
        tweak!(
            "mac.ai.text-understanding",
            "siri_ai",
            "Text understanding",
            "Stops the text understanding service.",
            "Text understanding extracts meaning from text for Apple features. Turning it off removes a background AI helper.",
            "Less AI text processing.",
            "Some Apple text features may be slower or unavailable.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.textunderstandingd")
        ),
        tweak!(
            "mac.ai.visual-intelligence",
            "siri_ai",
            "Visual intelligence",
            "Stops the visual intelligence service.",
            "Visual intelligence scans images for system AI features. Turning it off keeps image analysis local and reduces background work.",
            "No automatic image analysis.",
            "Visual lookup and image-based Apple features may not work.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.visualintelligenced")
        ),
        tweak!(
            "mac.ai.agent-store",
            "siri_ai",
            "Apple Intelligence agent store",
            "Stops the agent session store used by Apple Intelligence.",
            "The agent store keeps sessions for Apple Intelligence actions. It is not needed when those features are off.",
            "Less AI session storage and background work.",
            "Apple Intelligence actions lose their saved session context.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.GenerativeFunctions.agentstored")
        ),
        tweak!(
            "mac.ai.call-intelligence",
            "siri_ai",
            "Call intelligence",
            "Stops AI call analysis.",
            "Call intelligence summarizes calls on supported Macs. Turning it off removes a background analyzer.",
            "No automatic call summaries.",
            "Call summaries and related suggestions are unavailable.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.callintelligenced")
        ),
        tweak!(
            "mac.ai.intelligence-tasks",
            "siri_ai",
            "Intelligence task runner",
            "Stops the background runner for Apple Intelligence tasks.",
            "This runner executes deferred intelligence work. Turning it off reduces idle AI tasks.",
            "Fewer deferred AI tasks.",
            "Queued Apple Intelligence tasks do not run until it is enabled again.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.intelligencetasksd")
        ),
        tweak!(
            "mac.ai.synapse-links",
            "siri_ai",
            "Content linking",
            "Stops the service that builds links between notes and Safari content.",
            "Content linking indexes relationships between app content for Apple features. Turning it off removes an indexing helper.",
            "Less background content indexing.",
            "Backlinks and related-content suggestions stop updating.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.synapse.contentlinkingd")
        ),
        tweak!(
            "mac.ai.linked-notes-ui",
            "siri_ai",
            "Linked notes indicator",
            "Stops the linked-notes indicator UI service.",
            "This service draws backlink indicators in Notes. It is optional when content linking is off.",
            "One less UI helper in memory.",
            "Backlink indicators in Notes do not appear.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.LinkedNotesUIService")
        ),
        tweak!(
            "mac.ai.text-context",
            "siri_ai",
            "Personal context service",
            "Stops the personal context and personalization service on newer macOS releases.",
            "This service builds personal context for system features. Turning it off removes a background personalization task.",
            "Less background personalization.",
            "Personalized suggestions may be less relevant.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.textcontextd")
        ),
        // Apple advertising and suggestions
        tweak!(
            "mac.ads.personalized-ads",
            "ads_suggestions",
            "Personalized Apple ads",
            "Turns off Apple's personalized advertising switch for this user.",
            "The AdLib preference controls whether Apple uses your activity for targeted ads. This changes a user setting and is easy to reverse.",
            "Less personalized advertising.",
            "Ads you see in Apple apps are less relevant.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            defaults("com.apple.AdLib", "allowApplePersonalizedAdvertising")
        ),
        tweak!(
            "mac.ads.ad-identifier",
            "ads_suggestions",
            "Advertising identifier",
            "Turns off the advertising identifier used for relevant ads.",
            "The advertising identifier lets apps request a stable ad identifier. Turning it off limits cross-app ad personalization.",
            "Apps cannot use the ad identifier for targeting.",
            "Ad-supported apps may show less relevant ads.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            defaults("com.apple.AdLib", "allowIdentifierForAdvertising")
        ),
        tweak!(
            "mac.ads.proactive-engine",
            "ads_suggestions",
            "Proactive suggestions",
            "Stops the proactive engine that predicts useful actions.",
            "The proactive engine watches activity to suggest actions and content. Turning it off reduces prediction work and data collection.",
            "Fewer proactive suggestions and less background analysis.",
            "Siri suggestions and some contextual shortcuts become less useful.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.proactived")
        ),
        tweak!(
            "mac.ads.proactive-tracker",
            "ads_suggestions",
            "Proactive event tracking",
            "Stops proactive event tracking.",
            "This tracker records events used by proactive features. Turning it off reduces behavioral data collection.",
            "Less activity tracking for suggestions.",
            "Proactive features have less history to work with.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.proactiveeventtrackerd")
        ),
        tweak!(
            "mac.ads.knowledge-construction",
            "ads_suggestions",
            "Knowledge graph construction",
            "Stops background knowledge graph construction.",
            "The knowledge graph connects people, places, and events for suggestions. Turning it off removes a background builder.",
            "Less indexing for suggestions.",
            "Some Siri and Spotlight suggestions become less detailed.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.knowledgeconstructiond")
        ),
        tweak!(
            "mac.ads.reverse-template",
            "ads_suggestions",
            "Reverse template suggestions",
            "Stops the reverse template suggestion daemon.",
            "This daemon matches activity against suggestion templates. Turning it off reduces prediction work.",
            "Fewer templated suggestions.",
            "Some proactive suggestions stop appearing.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.reversetemplated")
        ),
        tweak!(
            "mac.ads.spotlight-knowledge",
            "ads_suggestions",
            "Spotlight knowledge suggestions",
            "Stops semantic Spotlight knowledge processing.",
            "Spotlight knowledge builds suggestions from indexed content. Turning it off does not disable file indexing itself.",
            "Less semantic analysis for suggestions.",
            "Spotlight suggestions are less rich.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.spotlightknowledged")
        ),
        tweak!(
            "mac.ads.spotlight-importer",
            "ads_suggestions",
            "Spotlight knowledge importer",
            "Stops the importer that feeds Spotlight knowledge.",
            "The importer prepares content for knowledge suggestions. Turning it off removes a background importer.",
            "Less background content import.",
            "Spotlight knowledge suggestions stop updating.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.spotlightknowledged.importer")
        ),
        tweak!(
            "mac.ads.navd",
            "ads_suggestions",
            "Time-to-leave predictions",
            "Stops commute and time-to-leave predictions.",
            "This daemon predicts when to leave for events. Turning it off reduces location-adjacent prediction work.",
            "Fewer location-based predictions.",
            "Calendar and Maps time-to-leave suggestions stop.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.navd")
        ),
        tweak!(
            "mac.ads.audio-routing",
            "ads_suggestions",
            "Audio route suggestions",
            "Stops the service that suggests nearby audio outputs.",
            "This service predicts useful audio and AirPlay routes. Turning it off removes automatic route suggestions.",
            "Fewer automatic output suggestions.",
            "You choose audio outputs manually in Control Center.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.intelligentroutingd")
        ),
        tweak!(
            "mac.ads.sensing-predict",
            "ads_suggestions",
            "Accessory predictions",
            "Stops predictions about nearby audio accessories on newer macOS releases.",
            "Sensing predictions suggest accessories and routes. Turning it off reduces proximity-based suggestion work.",
            "Less accessory prediction.",
            "Nearby-audio suggestions may not appear.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.sensingpredictd")
        ),
        tweak!(
            "mac.ads.news",
            "ads_suggestions",
            "Apple News daemon",
            "Stops the Apple News background daemon.",
            "The News daemon refreshes and prepares News content. It is unnecessary if you do not use Apple News.",
            "Less background news fetching.",
            "Apple News stops refreshing until it is enabled again.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.newsd")
        ),
        tweak!(
            "mac.ads.sports",
            "ads_suggestions",
            "Apple Sports data",
            "Stops the Apple Sports data daemon.",
            "The Sports daemon fetches scores and schedules. It is unnecessary if you do not follow teams in Apple Sports.",
            "Less background score fetching.",
            "Apple Sports stops updating scores in the background.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.sportsd")
        ),
        tweak!(
            "mac.ads.new-device-nags",
            "ads_suggestions",
            "Apple device suggestions",
            "Stops new-device and AppleCare outreach prompts.",
            "This agent shows prompts about new devices and services. Turning it off removes marketing-adjacent notifications.",
            "Fewer unsolicited Apple prompts.",
            "You will not see new-device or AppleCare outreach prompts.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            launchd("com.apple.ndoagent")
        ),
        // Background services and launch agents
        tweak!(
            "mac.background.quicklook-thumbnails",
            "background",
            "QuickLook thumbnails",
            "Stops the agent that generates Finder thumbnail previews.",
            "QuickLook thumbnails are rebuilt on demand. Turning the agent off saves background image work, but previews may take longer the first time.",
            "Less background image processing.",
            "Finder and Open dialogs show generic icons until previews are generated by another path.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.quicklook.ThumbnailsAgent")
        ),
        tweak!(
            "mac.background.voice-installer",
            "background",
            "Voice data installer",
            "Stops the installer that prepares speech voice data.",
            "The voice installer downloads and prepares voices for speech features. It is only needed when you use system voices.",
            "Less background download and disk work.",
            "New system voices are not installed automatically.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.speechdatainstallerd")
        ),
        tweak!(
            "mac.background.avatars",
            "background",
            "Memoji and avatar service",
            "Stops the avatar service used by Messages and contacts.",
            "The avatar service renders Memoji and contact images. Turning it off is safe if you do not use avatars.",
            "One less image service at login.",
            "Memoji and animated avatar features may not render.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.avatarsd")
        ),
        tweak!(
            "mac.background.stickers",
            "background",
            "Stickers service",
            "Stops the sticker service used by Messages.",
            "The sticker service prepares sticker assets. It is unnecessary if you do not use Messages stickers.",
            "Less background asset work.",
            "Stickers may not appear in Messages.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.stickersd")
        ),
        tweak!(
            "mac.background.web-inspector",
            "background",
            "Web Inspector",
            "Stops the Safari Web Inspector service.",
            "Web Inspector supports debugging Safari and web views. Turning it off removes a developer service you may not need.",
            "One less developer service in the background.",
            "Safari Web Inspector will not attach until it is enabled again.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.webinspectord")
        ),
        tweak!(
            "mac.background.web-push",
            "background",
            "Safari web push",
            "Stops WebKit push notifications for websites.",
            "WebKit push delivers website notifications to Safari. Turning it off stops website push delivery.",
            "Fewer background push connections.",
            "Websites cannot send push notifications through Safari.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.webkit.webpushd")
        ),
        tweak!(
            "mac.background.aos-push",
            "background",
            "Legacy iCloud push relay",
            "Stops the legacy Apple push relay.",
            "This old relay supports legacy iCloud push. Modern devices use the main push service, which is untouched.",
            "One less legacy background service.",
            "Legacy push features may not receive updates.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.AOSPushRelay")
        ),
        tweak!(
            "mac.background.facetime-store",
            "background",
            "FaceTime message store",
            "Stops the FaceTime message store service.",
            "This service stores FaceTime call messages. Turning it off removes a background store when FaceTime is not used.",
            "Less background call data.",
            "FaceTime message history may not sync locally.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.facetimemessagestored")
        ),
        tweak!(
            "mac.background.calendar-migration",
            "background",
            "Calendar bookmark migration",
            "Stops the one-time Calendar bookmark migration service.",
            "This one-shot job migrates old Calendar bookmarks. On a current Mac it usually has nothing to do.",
            "One less migration job at login.",
            "Old Calendar bookmark data is not migrated automatically.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::None,
            launchd("com.apple.calendar.CalendarAgentBookmarkMigrationService")
        ),
        tweak!(
            "mac.background.power-chime",
            "background",
            "Charging chime",
            "Stops the chime played when a laptop starts charging.",
            "The power chime is cosmetic. Turning it off removes a small audio agent.",
            "No charging sound.",
            "You lose the audible charging confirmation.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::None,
            launchd("com.apple.powerchime")
        ),
        // Unnecessary startup services
        tweak!(
            "mac.startup.safari-agent",
            "startup",
            "Safari startup agent",
            "Stops the Safari launch agent.",
            "The Safari agent starts with the login session to prepare Safari. Turning it off avoids that work when Safari is not your browser.",
            "Less work at login.",
            "The first Safari launch may be slightly slower.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.SafariLaunchAgent")
        ),
        tweak!(
            "mac.startup.screen-time-settings",
            "startup",
            "Screen Time settings agent",
            "Stops the Screen Time settings UI agent.",
            "This agent prepares the Screen Time settings interface. Screen Time itself is managed elsewhere; the agent only helps its settings UI.",
            "One less settings helper at login.",
            "Screen Time settings may load more slowly.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.ScreenTimeSettingsAgent")
        ),
        tweak!(
            "mac.startup.time-machine-helper",
            "startup",
            "Time Machine menu helper",
            "Stops the Time Machine menu helper.",
            "The helper powers the Time Machine menu and reminders. Backups themselves are handled by the backup daemon.",
            "One less menu helper in memory.",
            "The Time Machine menu may not show current progress.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.TMHelperAgent")
        ),
        tweak!(
            "mac.startup.icloud-notifications",
            "startup",
            "iCloud notifications",
            "Stops the iCloud user notification agent.",
            "This agent shows iCloud account notifications. Turning it off removes account-related prompts.",
            "Fewer iCloud notifications.",
            "iCloud account alerts may not appear.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.iCloudUserNotificationsd")
        ),
        tweak!(
            "mac.startup.apple-id-followup",
            "startup",
            "Apple ID follow-up prompts",
            "Stops the Apple ID follow-up UI.",
            "The follow-up UI shows account setup reminders. Turning it off removes those prompts.",
            "Fewer Apple ID reminders.",
            "Account setup reminders may not appear.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.FollowUpUI")
        ),
        tweak!(
            "mac.startup.icloud-mail",
            "startup",
            "iCloud Mail agent",
            "Stops the iCloud Mail agent.",
            "This agent supports iCloud Mail outside the Mail app. It is unnecessary if you do not use iCloud Mail.",
            "Less background mail work.",
            "iCloud Mail notifications may not arrive until Mail is opened.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.icloudmailagent")
        ),
        tweak!(
            "mac.startup.studentd",
            "startup",
            "Schoolwork service",
            "Stops the Schoolwork app service.",
            "This service supports the Schoolwork education app. It is unnecessary on a personal Mac.",
            "One less education service at login.",
            "Schoolwork features do not run.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.studentd")
        ),
        tweak!(
            "mac.startup.icloud-settings",
            "startup",
            "iCloud settings sync",
            "Stops syncing iCloud settings between devices.",
            "This agent syncs some system settings through iCloud. Turning it off keeps settings local to this Mac.",
            "Settings stay local.",
            "Settings no longer follow you to other Apple devices.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.cloudsettingssyncagent")
        ),
        tweak!(
            "mac.startup.language-assets",
            "startup",
            "Language asset updates",
            "Stops background language model asset downloads.",
            "This daemon downloads language assets used by Siri, dictation, and translation. It is unnecessary if you do not use those features.",
            "Less background download work.",
            "Language features may request their assets on demand later.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            launchd("com.apple.languageassetd")
        ),
        // Unwanted system features and integrations
        tweak!(
            "mac.system.spotlight-index",
            "system_features",
            "Spotlight file index",
            "Stops Spotlight indexing on every volume.",
            "Spotlight reads new and changed files to build the search index. Turning it off frees background CPU and disk activity. File search in Finder, Mail search, and launchers that use the index stop.",
            "Less background disk and CPU work.",
            "Cmd-Space file search, Finder search, and index-based launchers stop working. grep, git, and editor search are unaffected. Turning it back on rebuilds the index for 10–30 minutes.",
            Risk::High,
            None,
            Restart::None,
            spotlight_index()
        ),
        tweak!(
            "mac.system.game-center",
            "system_features",
            "Game Center",
            "Stops the Game Center daemon.",
            "Game Center handles achievements, friends, and game sessions. Turning it off is safe if you do not use Game Center.",
            "One less gaming social service.",
            "Game Center features and some game sign-ins are unavailable.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.gamed")
        ),
        tweak!(
            "mac.system.game-controller",
            "system_features",
            "Game controller service",
            "Stops the game controller daemon.",
            "This daemon manages connected game controllers. Turning it off is only appropriate if you never use a controller.",
            "Less background input-device work.",
            "Game controllers are not recognized until it is enabled again.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.GameController.gamecontrollerd")
        ),
        tweak!(
            "mac.system.game-saves",
            "system_features",
            "Game save service",
            "Stops the game save service.",
            "This service manages local game saves. It is unnecessary if you do not play games on this Mac.",
            "One less game-related service.",
            "Game saves may not sync or persist as expected.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.gamesaved")
        ),
        tweak!(
            "mac.system.homekit-radio",
            "system_features",
            "HomeKit Thread radio",
            "Stops the Thread radio service used by HomeKit.",
            "Thread radio supports Matter and HomeKit accessories. Turning it off is safe if you do not use HomeKit.",
            "Less radio and accessory discovery work.",
            "Thread-based HomeKit accessories cannot connect through this Mac.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.threadradiod")
        ),
        tweak!(
            "mac.system.sidecar-display",
            "system_features",
            "Sidecar display agent",
            "Stops the Sidecar display agent.",
            "Sidecar lets an iPad act as a second display. Turning off the agent removes that background support.",
            "One less continuity service.",
            "Sidecar display connections are unavailable.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.sidecar-display-agent")
        ),
        tweak!(
            "mac.system.sidecar-relay",
            "system_features",
            "Sidecar relay",
            "Stops the Sidecar relay service.",
            "The Sidecar relay connects supported iPads and Macs. It is unnecessary if you do not use Sidecar.",
            "Less continuity networking in the background.",
            "Sidecar and some iPad continuity features do not connect.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.sidecar-relay")
        ),
        tweak!(
            "mac.system.companion",
            "system_features",
            "Companion device relay",
            "Stops the Apple Watch and iPhone companion relay.",
            "The companion service connects an Apple Watch or iPhone to the Mac. Turning it off is appropriate only if you do not pair them.",
            "Less cross-device background work.",
            "Continuity features that depend on a paired device may not work.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.companiond")
        ),
        tweak!(
            "mac.system.apple-music",
            "system_features",
            "Apple Music daemon",
            "Stops the local Apple Music daemon.",
            "This daemon supports Apple Music playback and library services. Turning it off is safe if you use another player.",
            "Less background media work.",
            "Apple Music may not play or sync until it is enabled again.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.musicd")
        ),
        tweak!(
            "mac.system.media-sharing",
            "system_features",
            "Apple Music sharing",
            "Stops Apple Music sharing services.",
            "Media sharing handles shared playlists and listening activity. Turning it off is appropriate if you do not use Apple Music.",
            "Less media sharing in the background.",
            "Shared playlists and listening activity do not update.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.amp.mediasharingd")
        ),
        tweak!(
            "mac.system.media-stream",
            "system_features",
            "iCloud media stream",
            "Stops the iCloud media stream service.",
            "Media stream syncs purchased media through iCloud. Turning it off keeps media local.",
            "Less background media syncing.",
            "Purchased media does not sync through iCloud.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.mediastream.mstreamd")
        ),
        tweak!(
            "mac.system.media-continuity",
            "system_features",
            "Media continuity",
            "Stops media handoff between devices.",
            "Media continuity moves playback between Apple devices. It is unnecessary if you do not use Handoff.",
            "Less continuity traffic.",
            "Playback does not hand off between this Mac and other devices.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.mediacontinuityd")
        ),
        tweak!(
            "mac.system.books-assets",
            "system_features",
            "Apple Books assets",
            "Stops Apple Books asset downloads.",
            "This daemon downloads book assets in the background. Turning it off is safe if you do not use Apple Books.",
            "Less background book downloading.",
            "Apple Books may not download covers or assets automatically.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.bookassetd")
        ),
        tweak!(
            "mac.system.books-store",
            "system_features",
            "Apple Books data store",
            "Stops the Apple Books data store.",
            "The Books data store keeps library metadata. It is unnecessary if you do not use Apple Books.",
            "One less media library service.",
            "Apple Books library data may not update.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.bookdatastored")
        ),
        tweak!(
            "mac.system.maps-push",
            "system_features",
            "Apple Maps push",
            "Stops Apple Maps push updates.",
            "Maps push delivers live map updates. It is unnecessary if you use another maps service.",
            "Less background map traffic.",
            "Apple Maps live updates may lag.",
            Risk::Low,
            None,
            Restart::LogOut,
            launchd("com.apple.Maps.mapspushd")
        ),
        tweak!(
            "mac.system.maps-destinations",
            "system_features",
            "Apple Maps destinations",
            "Stops Apple Maps destination suggestions.",
            "This daemon prepares frequent destinations and routes. It is optional.",
            "Less location-adjacent map work.",
            "Maps destination suggestions are less useful.",
            Risk::Low,
            None,
            Restart::LogOut,
            launchd("com.apple.maps.destinationd")
        ),
        tweak!(
            "mac.system.safari-history",
            "system_features",
            "Safari history service",
            "Stops the Safari history service.",
            "Safari history records browsing history for Safari. Turning it off is safe if Safari is not your browser.",
            "One less Safari background service.",
            "Safari history may not be recorded or searchable.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.Safari.History")
        ),
        tweak!(
            "mac.system.safari-history-agent",
            "system_features",
            "Safari history agent",
            "Stops the Safari history helper.",
            "This helper supports Safari history across devices. It is unnecessary if you do not use Safari.",
            "Less background Safari synchronization.",
            "Safari history may not sync across devices.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.SafariHistoryServiceAgent")
        ),
        tweak!(
            "mac.system.safari-notifications",
            "system_features",
            "Safari website notifications",
            "Stops Safari website notification delivery.",
            "The Safari notification agent delivers website notifications. Turning it off stops those notifications.",
            "Fewer website notifications.",
            "Websites cannot notify you through Safari.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.SafariNotificationAgent")
        ),
        tweak!(
            "mac.system.translate",
            "system_features",
            "Apple Translate",
            "Stops the Apple Translate service.",
            "This service provides translation for system apps and Safari. Turning it off removes that service.",
            "Less background language work.",
            "Translate and Safari translation features are unavailable.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.translationd")
        ),
        tweak!(
            "mac.system.notes-exchange",
            "system_features",
            "Notes Exchange sync",
            "Stops Apple Notes Exchange sync.",
            "Notes Exchange syncs notes with Exchange accounts. It is unnecessary if you do not use Exchange notes.",
            "Less background note syncing.",
            "Exchange notes do not sync.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.notes.exchangenotesd")
        ),
        tweak!(
            "mac.system.watchlist",
            "system_features",
            "Apple TV watchlist",
            "Stops the Apple TV watchlist service.",
            "The watchlist service syncs Apple TV+ watchlists. It is unnecessary if you do not use the TV app.",
            "One less media service.",
            "The TV app watchlist does not update.",
            Risk::Low,
            None,
            Restart::LogOut,
            launchd("com.apple.watchlistd")
        ),
        tweak!(
            "mac.system.video-subscriptions",
            "system_features",
            "Video subscriptions",
            "Stops the Apple TV+ subscription service.",
            "This service manages video subscription state. It is unnecessary if you do not use Apple TV+.",
            "One less media subscription service.",
            "Apple TV+ subscription state may not refresh.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.videosubscriptionsd")
        ),
        tweak!(
            "mac.system.touch-bar-server",
            "system_features",
            "Touch Bar server",
            "Stops the Touch Bar server on Macs that have a Touch Bar.",
            "The Touch Bar server drives the Touch Bar. On a Mac without one it is harmless to turn off; on a Mac with one the bar stops responding.",
            "One less hardware UI service.",
            "The Touch Bar does not respond.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.touchbarserver")
        ),
        tweak!(
            "mac.system.touch-bar-control-strip",
            "system_features",
            "Touch Bar control strip",
            "Stops the Touch Bar control strip.",
            "The control strip is the persistent Touch Bar region. Turning it off only matters on Touch Bar Macs.",
            "Less Touch Bar UI work.",
            "The Touch Bar control strip disappears.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.controlstrip")
        ),
        tweak!(
            "mac.system.touch-bar-spaces",
            "system_features",
            "Touch Bar Spaces agent",
            "Stops the Touch Bar Spaces agent.",
            "This agent draws Spaces controls on the Touch Bar. It is unnecessary on Macs without a Touch Bar.",
            "Less Touch Bar UI work.",
            "Spaces controls are missing from the Touch Bar.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.SpacesTouchBarAgent.app")
        ),
        tweak!(
            "mac.system.touch-bar-now-playing",
            "system_features",
            "Touch Bar now playing",
            "Stops the Touch Bar now-playing controls.",
            "This service draws media controls on the Touch Bar. It is unnecessary on Macs without a Touch Bar.",
            "Less Touch Bar media work.",
            "Media controls are missing from the Touch Bar.",
            Risk::Medium,
            None,
            Restart::LogOut,
            launchd("com.apple.nowplayingtouchui")
        ),
        // Curated macOS UX and developer tweaks (opt-in)
        tweak!(
            "mac.ux.finder-path-bar",
            "ux_developer",
            "Finder path bar",
            "Shows the full folder path bar at the bottom of every Finder window.",
            "Displays the clickable breadcrumb path at the bottom of Finder windows so you can jump straight to parent directories.",
            "Instant folder context in Finder.",
            "Adds a thin path bar at the bottom of Finder windows.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.finder",
                "ShowPathbar",
                DefaultsValue::Bool(true),
                Some("Finder")
            )
        ),
        tweak!(
            "mac.ux.finder-extensions",
            "ux_developer",
            "Show all filename extensions",
            "Always displays file extensions in Finder.",
            "Reveals every filename extension across Finder and open/save sheets so disguised or ambiguous file types are immediately obvious.",
            "Clear file types and safer file handling.",
            "File extensions appear on all filenames in Finder.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "NSGlobalDomain",
                "AppleShowAllExtensions",
                DefaultsValue::Bool(true),
                Some("Finder")
            )
        ),
        tweak!(
            "mac.ux.finder-hidden-files",
            "ux_developer",
            "Show hidden dotfiles in Finder",
            "Shows dotfiles and hidden folders in Finder by default.",
            "Makes hidden configuration files such as `.env` and `.gitignore` visible in Finder without pressing Cmd-Shift-Dot each time.",
            "Faster access to dotfiles and developer directories.",
            "Hidden system files and `.DS_Store` entries become visible in Finder.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.finder",
                "AppleShowAllFiles",
                DefaultsValue::Bool(true),
                Some("Finder")
            )
        ),
        tweak!(
            "mac.ux.ds-store-network",
            "ux_developer",
            "Avoid .DS_Store on network shares",
            "Stops Finder from writing `.DS_Store` metadata files to network volumes.",
            "Prevents Finder from leaving `.DS_Store` clutter on SMB, NFS, and AFP network drives shared with Windows or Linux teammates.",
            "Cleaner shared network folders.",
            "Finder will not store custom icon positions on network volumes.",
            Risk::Low,
            None,
            Restart::LogOut,
            defaults_typed(
                "com.apple.desktopservices",
                "DSDontWriteNetworkStores",
                DefaultsValue::Bool(true),
                None
            )
        ),
        tweak!(
            "mac.ux.ds-store-usb",
            "ux_developer",
            "Avoid .DS_Store on USB drives",
            "Stops Finder from writing `.DS_Store` metadata files to removable USB volumes.",
            "Keeps FAT32/exFAT flash drives and SD cards free of Finder metadata clutter when moved between devices.",
            "Cleaner removable drives.",
            "Finder will not persist custom folder view layouts on USB drives.",
            Risk::Low,
            None,
            Restart::LogOut,
            defaults_typed(
                "com.apple.desktopservices",
                "DSDontWriteUSBStores",
                DefaultsValue::Bool(true),
                None
            )
        ),
        tweak!(
            "mac.ux.dock-autohide-delay",
            "ux_developer",
            "Instant Dock auto-hide response",
            "Removes the pause before a hidden Dock slides onto screen.",
            "Sets `com.apple.dock autohide-delay` to `0.0` seconds so hovering at the screen edge brings up the Dock immediately.",
            "Snappier Dock access when auto-hide is on.",
            "Brief edge hovers will reveal the Dock right away.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.dock",
                "autohide-delay",
                DefaultsValue::Float(0.0),
                Some("Dock")
            )
        ),
        tweak!(
            "mac.ux.dock-autohide-speed",
            "ux_developer",
            "Faster Dock slide animation",
            "Shortens the Dock show and hide slide duration.",
            "Sets `com.apple.dock autohide-time-modifier` to `0.15` so the Dock opens and closes briskly.",
            "Faster workspace transitions.",
            "The Dock animation feels brisker than the macOS default.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.dock",
                "autohide-time-modifier",
                DefaultsValue::Float(0.15),
                Some("Dock")
            )
        ),
        tweak!(
            "mac.ux.screenshot-png",
            "ux_developer",
            "Lossless PNG screenshots",
            "Saves macOS screenshots in lossless PNG format.",
            "Sets `com.apple.screencapture type` to `png` for crisp UI captures without JPEG artifacts.",
            "Sharp text and interface captures.",
            "Screenshots use slightly more disk space than JPEG.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.screencapture",
                "type",
                DefaultsValue::String("png".to_owned()),
                Some("SystemUIServer")
            )
        ),
        tweak!(
            "mac.ux.screenshot-no-shadow",
            "ux_developer",
            "Window screenshots without drop shadow",
            "Omits the wide translucent shadow around window screenshots.",
            "Sets `com.apple.screencapture disable-shadow` to `true` so Cmd-Shift-4-Space captures produce tight, documentation-ready images.",
            "Smaller, cleaner window captures.",
            "Window screenshots will no longer include the macOS shadow border.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.screencapture",
                "disable-shadow",
                DefaultsValue::Bool(true),
                Some("SystemUIServer")
            )
        ),
        tweak!(
            "mac.ux.screenshot-location",
            "ux_developer",
            "Save screenshots to Desktop/Screenshots",
            "Routes new screenshots into a dedicated `~/Desktop/Screenshots` folder.",
            "Keeps the main Desktop tidy by setting `com.apple.screencapture location` to `~/Desktop/Screenshots`.",
            "A cleaner Desktop with organized captures.",
            "New screenshots appear inside `Desktop/Screenshots` instead of directly on the Desktop.",
            Risk::Low,
            None,
            Restart::None,
            defaults_typed(
                "com.apple.screencapture",
                "location",
                DefaultsValue::String("~/Desktop/Screenshots".to_owned()),
                Some("SystemUIServer")
            )
        ),
        tweak!(
            "mac.ux.fast-key-repeat",
            "ux_developer",
            "Fast keyboard repeat rate",
            "Increases key repeat speed for faster cursor navigation and editing.",
            "Sets `NSGlobalDomain KeyRepeat` to `2` (30 ms per repeat), matching common developer editor setups.",
            "Faster cursor movement and deletion in editors and terminals.",
            "Holding a key repeats noticeably faster after signing out and back in.",
            Risk::Low,
            None,
            Restart::LogOut,
            defaults_typed("NSGlobalDomain", "KeyRepeat", DefaultsValue::Int(2), None)
        ),
        tweak!(
            "mac.ux.fast-initial-key-repeat",
            "ux_developer",
            "Shorter initial key repeat delay",
            "Reduces the delay before a held key begins repeating.",
            "Sets `NSGlobalDomain InitialKeyRepeat` to `15` (225 ms) so navigation keys kick in sooner.",
            "More responsive keyboard navigation.",
            "Keys start repeating sooner if held slightly longer than a tap.",
            Risk::Low,
            None,
            Restart::LogOut,
            defaults_typed(
                "NSGlobalDomain",
                "InitialKeyRepeat",
                DefaultsValue::Int(15),
                None
            )
        ),
        tweak!(
            "mac.ux.reduce-motion",
            "ux_developer",
            "Reduce UI motion",
            "Replaces macOS zoom and Space-switch animations with gentle cross-fades.",
            "Sets `com.apple.universalaccess reduceMotion` to `true`, making desktop and full-screen transitions feel immediate.",
            "Instant Space switches and less visual motion.",
            "Window zoom and parallax animations are replaced by fades.",
            Risk::Low,
            None,
            Restart::LogOut,
            defaults_typed(
                "com.apple.universalaccess",
                "reduceMotion",
                DefaultsValue::Bool(true),
                None
            )
        ),
    ];

    for tweak in &mut tweaks {
        if tweak.category == "ux_developer" {
            tweak.apply_enables = true;
        }
    }

    // Version gates. They are kept next to the catalog so a label that only
    // ships on a newer macOS is reported as unavailable instead of failing.
    for tweak in &mut tweaks {
        match tweak.id.as_str() {
            "mac.telemetry.sqlite" | "mac.telemetry.share-reporting" => {
                tweak.min_version = Some(26);
            }
            "mac.ai.intelligence-context"
            | "mac.ai.ml-runtime"
            | "mac.ai.text-understanding"
            | "mac.ai.visual-intelligence"
            | "mac.ai.agent-store"
            | "mac.ai.call-intelligence"
            | "mac.ai.intelligence-tasks"
            | "mac.ai.synapse-links" => {
                tweak.min_version = Some(15);
            }
            "mac.ai.text-context" | "mac.ads.sensing-predict" => {
                tweak.min_version = Some(26);
            }
            "mac.system.touch-bar-server"
            | "mac.system.touch-bar-control-strip"
            | "mac.system.touch-bar-spaces"
            | "mac.system.touch-bar-now-playing" => {
                tweak.max_version = Some(26);
            }
            _ => {}
        }
    }
    // The Spotlight row is a large, explicit action: it always needs consent.
    if let Some(tweak) = tweaks
        .iter_mut()
        .find(|tweak| tweak.id == "mac.system.spotlight-index")
    {
        tweak.consent_required = true;
    }

    finalize(
        TargetPlatform::MacOs,
        vec![
            category(
                "telemetry",
                "Telemetry and diagnostics",
                "Reports, analytics, and background diagnostic collection.",
            ),
            category(
                "siri_ai",
                "Siri and Apple Intelligence",
                "Siri services and on-device intelligence runtimes.",
            ),
            category(
                "background",
                "Background services and launch agents",
                "Helpers that keep preparing content and assets after login.",
            ),
            category(
                "ads_suggestions",
                "Apple advertising and suggestions",
                "Advertising preferences, proactive suggestions, and content predictions.",
            ),
            category(
                "startup",
                "Unnecessary startup services",
                "Agents that start with the login session for optional features.",
            ),
            category(
                "system_features",
                "Unwanted system features and integrations",
                "Optional Apple features and device integrations you may never use.",
            ),
            category(
                "ux_developer",
                "UX and developer tweaks",
                "Finder, Dock, screenshots, keyboard repeat, and motion preferences.",
            ),
            category(
                "third_party_startup",
                "Third-party login items and agents",
                "User and system LaunchAgents installed by third-party applications.",
            ),
        ],
        tweaks,
    )
}
