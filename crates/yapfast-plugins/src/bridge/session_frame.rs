use super::*;
use yapfast_plugin_api::message::FaultKind;

impl Session {
    /// Handles one frame from the helper.
    pub(super) fn on_frame(&mut self, shared: &Arc<Shared>, frame: Frame) -> Option<Ending> {
        let message: FromHelper = match serde_json::from_slice(&frame.payload) {
            Ok(message) => message,
            Err(error) => {
                // A frame this build can't read is a version skew the hello
                // should have caught; it is dropped rather than fatal, so the
                // rest of the plugins keep working.
                tracing::warn!(failure = ?error.classify(), kind = frame.kind as u8, "invalid helper frame");
                return None;
            }
        };
        match message {
            FromHelper::Ready { api, .. } => {
                tracing::debug!(api, "the plugin helper greeted twice");
                None
            }
            FromHelper::Call {
                plugin,
                call,
                request,
            } => {
                // The number the guest was told to expect its answer under, not
                // the frame's: only the helper's runtime knows which call it is
                // answering, so it travels in the message.
                self.on_call(shared, call, plugin, request);
                None
            }
            FromHelper::Activated { plugin, .. } => {
                // Its answer: forgetting the request here is what stops the
                // deadline from faulting a plugin that loaded perfectly well.
                // The other answers clear their own request where they are
                // handled, because those handlers need the purpose they carried.
                self.pending.remove(&frame.id);
                self.active.insert(plugin.clone());
                let status = PluginStatus::Active;
                shared.registry_mut().set_status(&plugin, status.clone());
                shared.announce(Notice::Status { plugin, status });
                // A swap waiting on this instance goes on to its next step.
                self.swap_answered(shared, frame.id);
                None
            }
            FromHelper::Deactivated { plugin, state } => {
                self.pending.remove(&frame.id);
                self.active.remove(&plugin);
                // What it handed on is kept until the swap that stopped it loads
                // its replacement, which is how a plugin's state crosses an
                // update.
                if state.is_some() {
                    self.handoff.insert(plugin.clone(), state);
                }
                let status = PluginStatus::Enabled;
                shared.registry_mut().set_status(&plugin, status.clone());
                shared.announce(Notice::Status { plugin, status });
                self.swap_answered(shared, frame.id);
                None
            }
            FromHelper::Invoked {
                answer_base64,
                fault,
            } => {
                self.calls.retain(|call| call.frame != frame.id);
                let Some(pending) = self.pending.remove(&frame.id) else {
                    tracing::debug!("a call between plugins answered after its budget");
                    return None;
                };
                let Purpose::Invocation {
                    caller,
                    call,
                    function,
                } = pending.purpose
                else {
                    return None;
                };
                let answer = match fault {
                    Some(fault) => HostReturn::Error {
                        message: format!("`{function}` failed: {}", fault.reason),
                    },
                    None => match answer_base64 {
                        Some(answer) => HostReturn::Ok(serde_json::json!({
                            "answer_base64": answer,
                        })),
                        None => HostReturn::Ok(serde_json::json!(null)),
                    },
                };
                self.reply(&caller, call, answer);
                None
            }
            FromHelper::HookDone {
                outcome,
                failures,
                by,
            } => {
                self.on_hook_done(shared, frame.id, outcome, failures, by);
                None
            }
            FromHelper::CommandDone { plugin, outcome } => {
                self.on_command_done(frame.id, shared, &plugin, outcome);
                None
            }
            FromHelper::Decorated {
                plugin,
                message,
                tree,
                hide,
                hide_media,
                blur_media,
                blur_label,
                collapse,
                hide_embeds,
                annotation,
                marks,
                author,
                pictures,
                tooltips,
                emoji,
                replace,
                reactions,
                hide_links,
                sticker_links,
            } => {
                self.pending.remove(&frame.id);
                self.on_decorated(
                    shared,
                    &plugin,
                    &message,
                    tree,
                    crate::slots::Hidden {
                        row: hide,
                        media: hide_media,
                        blur: blur_media,
                        collapse,
                        embeds: hide_embeds,
                    },
                    super::session_decorate::Said {
                        blur_label,
                        annotation,
                        marks,
                        author,
                        pictures,
                        tooltips,
                        emoji,
                        replace,
                        reactions,
                        hide_links,
                        sticker_links,
                    },
                );
                None
            }
            FromHelper::Identity {
                plugin,
                person,
                server,
                identity,
            } => {
                self.pending.remove(&frame.id);
                self.on_identity(shared, &plugin, &person, server, identity);
                None
            }
            FromHelper::CodeBlock {
                plugin,
                block,
                spans,
            } => {
                self.pending.remove(&frame.id);
                self.on_code_block(shared, &plugin, &block, spans);
                None
            }
            FromHelper::MemberDecorated {
                plugin,
                member,
                badge,
            } => {
                self.pending.remove(&frame.id);
                self.on_member_decorated(shared, &plugin, &member, badge);
                None
            }
            FromHelper::EventDone { .. } => None,
            FromHelper::Status { plugin, status } => {
                if !matches!(status, PluginStatus::Active) {
                    self.active.remove(&plugin);
                    // An instance that isn't running can't be told of a change:
                    // the next one asks again when it starts.
                    if !self.active.contains(&plugin) {
                        self.watchers.remove(&plugin);
                    }
                }
                shared.registry_mut().set_status(&plugin, status.clone());
                shared.announce(Notice::Status { plugin, status });
                None
            }
            FromHelper::Fault { plugin, fault } => {
                self.watchers.remove(&plugin);
                // It answers the start it was for, whose deadline would
                // otherwise fault the plugin again later, up or not.
                if let Some(Purpose::Agent { .. }) =
                    self.pending.get(&frame.id).map(|asked| &asked.purpose)
                {
                    self.pending.remove(&frame.id);
                }
                self.on_fault(shared, plugin, fault);
                // A fault is this step's answer too: the plugin it was about is
                // gone, and the swap carries on rather than waiting for an
                // instance that doesn't exist.
                self.swap_answered(shared, frame.id);
                None
            }
            FromHelper::Usage {
                plugin,
                cpu_micros,
                calls,
                memory_bytes,
            } => {
                let cpu = Duration::from_micros(cpu_micros);
                crate::devtools::used(plugin.as_str(), cpu);
                shared
                    .usage
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .entry(plugin)
                    .or_default()
                    .note(Instant::now(), cpu, calls, memory_bytes);
                None
            }
            FromHelper::Log { plugin, record } => {
                shared.registry_mut().note_log(&plugin, record);
                None
            }
            FromHelper::Bye { .. } => Some(self.ending("helper_exit")),
        }
    }

    /// Records a fault and stops routing work to a plugin that failed.
    pub(super) fn on_fault(&mut self, shared: &Arc<Shared>, plugin: PluginId, fault: Fault) {
        tracing::warn!(%plugin, kind = ?fault.kind, "plugin fault");
        self.active.remove(&plugin);
        if matches!(fault.kind, FaultKind::BadModule) {
            // A module that didn't instantiate has to be handed over again
            // before the next trigger can try it.
            self.loaded.remove(&plugin);
        }
        let kind = fault.kind;
        let reason = fault.reason;
        note_failure(shared, &plugin, &reason);
        // The helper reports a suspension just before the fault that caused it.
        // One that failed more slowly than the helper counts is out of tries
        // here.
        let suspended = shared
            .registry()
            .entry(&plugin)
            .is_some_and(|entry| matches!(entry.status, PluginStatus::Suspended { .. }))
            || (starts_again(&kind) && self.recent_restarts(&plugin).len() >= RESTARTS);
        if suspended {
            // An answer to a start says only that it failed: the fault before
            // it said why, and for how long the plugin is down.
            let answer = matches!(kind, FaultKind::ActivateFailed);
            let mut registry = shared.registry_mut();
            if !(answer && registry.entry(&plugin).is_some_and(|entry| !entry.wakes())) {
                registry.keep_down(
                    &plugin,
                    if matches!(kind, FaultKind::Deadline) {
                        Down::Until(Instant::now() + RESTART_WINDOW)
                    } else {
                        Down::UntilTurnedOn
                    },
                );
            }
        }
        let status = if suspended {
            PluginStatus::Suspended { reason }
        } else {
            PluginStatus::Faulted {
                reason,
                memory_pages: 0,
            }
        };
        shared.registry_mut().set_status(&plugin, status.clone());
        // What a plugin that faulted drew goes with its instance: nothing is
        // left to move or take it away, and it draws afresh when it runs again.
        shared.announce(Notice::SlotsGone(plugin.clone()));
        shared.announce(Notice::Status {
            plugin: plugin.clone(),
            status,
        });
        if !suspended {
            self.start_again(shared, plugin, kind);
        }
    }

    /// What a plugin drew is gone with it, and one that only draws may hear
    /// nothing that would start it again, so a slow or thrown call starts it
    /// anew. A busy computer alone can make a healthy plugin miss a deadline.
    fn start_again(&mut self, shared: &Arc<Shared>, plugin: PluginId, kind: FaultKind) {
        if !starts_again(&kind) || self.swap.is_some() {
            return;
        }
        let tries = self.recent_restarts(&plugin);
        if tries.len() < RESTARTS {
            tries.push(Instant::now());
            self.activate(shared, &plugin);
        }
    }

    /// When a plugin was started again, inside [`RESTART_WINDOW`].
    pub(super) fn recent_restarts(&mut self, plugin: &PluginId) -> &mut Vec<Instant> {
        let tries = self.restarted.entry(plugin.clone()).or_default();
        tries.retain(|at| at.elapsed() < RESTART_WINDOW);
        tries
    }
}

/// The faults that end a plugin's instance and say nothing about whether the
/// next would do better.
fn starts_again(kind: &FaultKind) -> bool {
    matches!(kind, FaultKind::Deadline | FaultKind::Trap)
}
