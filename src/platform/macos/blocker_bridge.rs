use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, NSError, NSString, NSURL};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};

use crate::core::blocker::CompiledRuleBundle;

type ReadyCallback = Box<dyn FnOnce(Result<Retained<WKContentRuleList>, String>)>;

/// Returns the on-disk directory used for WebKit's compiled content rule store:
/// `~/Library/Caches/com.drieice.browser/content-rules`.
pub fn rules_cache_dir() -> PathBuf {
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("Library").join("Caches"))
        .unwrap_or_else(std::env::temp_dir);
    base.join("com.drieice.browser").join("content-rules")
}

fn deliver_once(
    slot: &Rc<RefCell<Option<ReadyCallback>>>,
    result: Result<Retained<WKContentRuleList>, String>,
) {
    if let Some(cb) = slot.borrow_mut().take() {
        cb(result);
    }
}

/// Looks up a previously compiled `WKContentRuleList` by its deterministic hash
/// identifier in `~/Library/Caches/com.drieice.browser/content-rules/`. On cache
/// miss, compiles the JSON bundle via WebKit and caches it for subsequent launches.
///
/// Delivers the resulting `Retained<WKContentRuleList>` to `on_ready` on the main thread.
pub fn load_or_compile_rules(
    mtm: MainThreadMarker,
    bundle: CompiledRuleBundle,
    on_ready: impl FnOnce(Result<Retained<WKContentRuleList>, String>) + 'static,
) {
    let cache_dir = rules_cache_dir();
    let _ = std::fs::create_dir_all(&cache_dir);

    let ns_path = NSString::from_str(&cache_dir.to_string_lossy());
    let store_url = NSURL::fileURLWithPath_isDirectory(&ns_path, true);

    // SAFETY: `store_url` is a valid directory file URL and `mtm` proves we are on the main thread.
    let store = unsafe {
        WKContentRuleListStore::storeWithURL(Some(&store_url), mtm)
            .or_else(|| WKContentRuleListStore::defaultStore(mtm))
    };

    let Some(store) = store else {
        on_ready(Err(
            "Failed to initialize WKContentRuleListStore".to_string()
        ));
        return;
    };

    let callback: Rc<RefCell<Option<ReadyCallback>>> = Rc::new(RefCell::new(Some(Box::new(
        on_ready,
    ))));
    let identifier = bundle.identifier;
    let json = bundle.json;
    let ns_identifier = NSString::from_str(&identifier);

    let store_for_compile = store.clone();
    let cb_for_lookup = Rc::clone(&callback);

    let lookup_block = RcBlock::new(
        move |rule_list_ptr: *mut WKContentRuleList, _err_ptr: *mut NSError| {
            // Fast path: cached compiled bytecode already present on disk.
            if !rule_list_ptr.is_null() {
                // SAFETY: WebKit passes a valid borrowed `WKContentRuleList*` on the main thread;
                // `Retained::retain` increments its retain count so Rust owns a strong reference.
                if let Some(rule_list) = unsafe { Retained::retain(rule_list_ptr) } {
                    prune_stale_rules(&store_for_compile, &identifier);
                    deliver_once(&cb_for_lookup, Ok(rule_list));
                    return;
                }
            }

            // Cache miss: compile JSON into WebKit's native DFA bytecode and persist it.
            let cb_for_compile = Rc::clone(&cb_for_lookup);
            let store_for_prune = store_for_compile.clone();
            let current_id = identifier.clone();
            let ns_id = NSString::from_str(&identifier);
            let ns_json = NSString::from_str(&json);

            let compile_block = RcBlock::new(
                move |compiled_ptr: *mut WKContentRuleList, compile_err_ptr: *mut NSError| {
                    if !compiled_ptr.is_null() {
                        // SAFETY: WebKit passes a valid borrowed `WKContentRuleList*` on the main thread.
                        if let Some(rule_list) = unsafe { Retained::retain(compiled_ptr) } {
                            prune_stale_rules(&store_for_prune, &current_id);
                            deliver_once(&cb_for_compile, Ok(rule_list));
                            return;
                        }
                    }

                    let message = if !compile_err_ptr.is_null() {
                        // SAFETY: WebKit passes a valid `NSError*` when compilation fails.
                        unsafe { (&*compile_err_ptr).localizedDescription().to_string() }
                    } else {
                        "Unknown WebKit content rule compilation error".to_string()
                    };
                    deliver_once(&cb_for_compile, Err(message));
                },
            );

            // SAFETY: Both strings and the block are valid; WebKit copies the block and invokes it
            // on the main thread once compilation finishes.
            unsafe {
                store_for_compile
                    .compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                        Some(&ns_id),
                        Some(&ns_json),
                        Some(&compile_block),
                    );
            }
        },
    );

    // SAFETY: `ns_identifier` and `lookup_block` are valid; WebKit copies the block and invokes it
    // on the main thread.
    unsafe {
        store.lookUpContentRuleListForIdentifier_completionHandler(
            Some(&ns_identifier),
            Some(&lookup_block),
        );
    }
}

/// Removes obsolete `drieice-rules-*` bytecode entries left over from previous custom blocklist hashes.
fn prune_stale_rules(store: &Retained<WKContentRuleListStore>, active_identifier: &str) {
    let store_for_remove = store.clone();
    let active_id = active_identifier.to_string();

    let list_block = RcBlock::new(move |ids_ptr: *mut NSArray<NSString>| {
        if ids_ptr.is_null() {
            return;
        }
        // SAFETY: WebKit passes a valid borrowed `NSArray<NSString>*` on the main thread.
        let ids = unsafe { &*ids_ptr };
        let count = ids.count();
        for idx in 0..count {
            let id = ids.objectAtIndex(idx);
            let id_str = id.to_string();
            if id_str.starts_with("drieice-rules-") && id_str != active_id {
                let noop = RcBlock::new(|_err: *mut NSError| {});
                // SAFETY: Main-thread removal of stale rule list entry.
                unsafe {
                    store_for_remove.removeContentRuleListForIdentifier_completionHandler(
                        Some(&id),
                        Some(&noop),
                    );
                }
            }
        }
    });

    // SAFETY: Main-thread query of available content rule list identifiers.
    unsafe {
        store.getAvailableContentRuleListIdentifiers(Some(&list_block));
    }
}
