use super::{BTreeMap, Context, Duration, Path, TerminalWindow};

pub(in crate::desktop::window) fn watch_session_titles(
    preferences: Option<&Path>,
    cx: &mut Context<TerminalWindow>,
) {
    let executor = cx.background_executor().clone();
    let cache = preferences
        .map(|path| path.with_file_name("sidebar-session-titles.json"));
    cx.spawn(async move |view, cx| {
        loop {
            let Ok(sources) = view.read_with(cx, |view, cx| {
                if view.sidebar.hidden {
                    return Vec::new();
                }
                view.tabs
                    .entries()
                    .iter()
                    .filter(|(_, tab)| tab.location.bombyx.is_none())
                    .filter_map(|(id, tab)| Some((*id, tab.agent_lookup(cx)?)))
                    .collect()
            }) else {
                break;
            };
            if !sources.is_empty() {
                let cache = cache.clone();
                let updates = executor
                    .spawn(async move {
                        let sessions: Vec<_> = sources
                            .into_iter()
                            .map(|(tab, source)| {
                                let key = source.read().and_then(|agent| {
                                    Some((agent.program, agent.id?))
                                });
                                (tab, key)
                            })
                            .collect();
                        let wanted: std::collections::BTreeSet<_> = sessions
                            .iter()
                            .filter_map(|(_, key)| *key)
                            .collect();
                        let titles = if wanted.is_empty() {
                            BTreeMap::new()
                        } else {
                            crate::session_catalog::titles(
                                &wanted,
                                cache.as_deref(),
                            )
                        };
                        sessions
                            .into_iter()
                            .map(|(tab, key)| {
                                (
                                    tab,
                                    key.and_then(|key| {
                                        titles.get(&key).cloned()
                                    }),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let mut changed = false;
                    for (id, title) in updates {
                        if view.tab(id).is_none()
                            || view.session_titles.get(&id) == title.as_ref()
                        {
                            continue;
                        }
                        changed = true;
                        if let Some(title) = title {
                            view.session_titles.insert(id, title);
                        } else {
                            view.session_titles.remove(&id);
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                });
            }
            executor.timer(Duration::from_secs(12)).await;
        }
    })
    .detach();
}
