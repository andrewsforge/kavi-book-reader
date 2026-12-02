//! Owned cancellation receiver, independent of an awaited matching worker.
use dioxus::prelude::*;
use serde::Deserialize;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

static NEXT_CONTROL: AtomicU64 = AtomicU64::new(1);

/// Source cancellation owner; dropping it interrupts the matching worker.
pub(in crate::paginator_bridge::navigation) struct Control {
    /// Current submitted query, or zero after cancellation.
    pub(in crate::paginator_bridge::navigation) current: Arc<AtomicU64>,
    task: dioxus::core::Task,
    owner: u64,
}
#[derive(Deserialize)]
struct Command {
    start: Option<u64>,
    cancel: Option<u64>,
}
impl Control {
    /// Install an independent control receiver; closing never waits for a batch.
    pub(in crate::paginator_bridge::navigation) fn new(source: u64) -> Self {
        let owner = NEXT_CONTROL.fetch_add(1, Ordering::Relaxed);
        let current = Arc::new(AtomicU64::new(0));
        let receiver = Arc::clone(&current);
        let mut eval = document::eval(&format!(
            r"
          var channel=dioxus,source='{source}',pending=new Map(),stopped=false,finish;
          var ending=new Promise(resolve=>finish=resolve);
          var mine=window.kaviSearchControl=function(command){{
            if(stopped)return Promise.resolve(false);
            if(command.start!==undefined)return new Promise((resolve,reject)=>{{pending.set(command.start,resolve);try{{channel.send(command);}}catch(error){{pending.delete(command.start);stop();reject(error);}}}});
            try{{channel.send(command);return Promise.resolve(true);}}catch(error){{stop();return Promise.resolve(false);}}
          }};mine.source=source;mine.owner='{owner}';
          function stop(){{stopped=true;pending.forEach(resolve=>resolve(false));pending.clear();finish({{stop:true}});if(window.kaviSearchControl===mine){{window.kaviSearchControl=null;window.dispatchEvent(new Event('kavi:lookup'));}}}}
          window.__kaviSearchControlStop=function(){{stop();try{{channel.send(null);}}catch(error){{}}}};
          while(!stopped){{
            try{{var reply=await Promise.race([channel.recv(),ending]);if(reply.stop){{stop();break;}}var resolve=pending.get(reply.start);if(resolve){{pending.delete(reply.start);resolve(true);}}}}
            catch(error){{stop();}}
          }}
        "
        ));
        let task = spawn(async move {
            while let Ok(command) = eval.recv::<Option<Command>>().await {
                let Some(command) = command else {
                    break;
                };
                if let Some(start) = command.start {
                    receiver.store(start, Ordering::Relaxed);
                    if let Err(error) = eval.send(serde_json::json!({"start":start})) {
                        super::super::super::rust_layout::trace_failure(
                            source,
                            "Search registration acknowledgement failed",
                            &error.to_string(),
                        );
                        break;
                    }
                }
                if let Some(cancel) = command.cancel {
                    // A late close cannot cancel its replacement query.
                    if receiver.load(Ordering::Relaxed) == cancel {
                        receiver.store(0, Ordering::Relaxed);
                    }
                }
            }
            receiver.store(0, Ordering::Relaxed);
            if let Err(error) = eval.send(serde_json::json!({"stop":true})) {
                super::super::super::rust_layout::trace_failure(
                    source,
                    "Search control shutdown acknowledgement failed",
                    &error.to_string(),
                );
                document::eval(&format!("if(window.kaviSearchControl?.owner==='{owner}')window.__kaviSearchControlStop();"));
            }
        });
        Self {
            current,
            task,
            owner,
        }
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        self.current.store(0, Ordering::Relaxed);
        self.task.cancel();
        document::eval(&format!(
            "if(window.kaviSearchControl?.owner==='{0}')window.__kaviSearchControlStop();",
            self.owner
        ));
    }
}
