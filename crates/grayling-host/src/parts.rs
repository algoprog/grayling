//! The parts the `grayling` program is made of: the real ones, or (with `GRAYLING_FAKE=1`) a fake brain and a set-up that is ready at
//! once, with the real stores, protocol and queue.

use std::sync::Arc;

use grayling_protocol::paths::Paths;

use crate::adopt::RealAdopter;
use crate::fake::{self, PretendLearn, ReadySetup};
use crate::learn::{LearnAdapter, LearnOptions};
use crate::memory::System;
use crate::seams::*;
use crate::setup::{FetchPythons, RealSetup, fetcher};
use crate::store::FileStore;

impl Parts {
    /// What the program runs on: the real parts, or the fake brain when `GRAYLING_FAKE` asks for it.
    pub fn standard(paths: &Paths) -> Parts {
        Parts::build(paths, fake::wanted())
    }

    /// The real parts over the folders of `paths`, with the fake brain, a set-up that is ready at once and no learning when `fake`.
    pub fn build(paths: &Paths, fake: bool) -> Parts {
        let fetch = fetcher(&paths.data, &paths.cache);
        let setup: Arc<dyn Setup> =
            if fake { Arc::new(ReadySetup::new(paths.data.clone())) } else { Arc::new(RealSetup::new(fetch.clone())) };
        if !fake {
            // Marks the release in use, and clears the folders of older ones that nobody has used for a week.
            fetch.tidy();
        }
        let store = FileStore::new(&paths.data, setup.clone());
        let memory: Arc<dyn crate::memory::MemoryProbe> = Arc::new(System);
        let learn: Arc<dyn Learn> = if fake {
            Arc::new(PretendLearn)
        } else {
            LearnAdapter::new(LearnOptions {
                data: paths.data.clone(),
                store: store.clone(),
                setup: setup.clone(),
                memory: memory.clone(),
                pythons: Arc::new(FetchPythons::new(fetch.clone())),
            })
        };
        let brain: BrainFactory = if fake {
            fake::brain()
        } else {
            Box::new(|| {
                #[cfg(feature = "engine")]
                {
                    Box::new(crate::real::RealBrain::new())
                }
                #[cfg(not(feature = "engine"))]
                {
                    Box::new(crate::standins::NoBrain)
                }
            })
        };
        let adopt = RealAdopter::new(&paths.data, store.clone(), fetch);
        Parts { brain, setup, store, learn, adopt, memory }
    }
}
