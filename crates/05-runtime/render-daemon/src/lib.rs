//! Runtime pipeline primitives for explicit scene registration and render jobs.
use denoiser::{CheckedDenoiser, MockDenoiser};
use path_tracer::{
    CancellationToken, EngineProgress, MockRenderer as EngineMockRenderer,
    RendererBackend as EngineRendererBackend,
};
use protocol::{
    Aovs, RenderError, RenderErrorCode, RenderEvent, RenderId, RenderProgress, RenderRequest,
    RendererBackend,
};
use scene_graph::{contracts::SceneId, Scene};
use std::{
    collections::HashMap,
    sync::{mpsc, Arc, Mutex, RwLock},
    thread::{self, JoinHandle},
};

#[derive(Clone, Default)]
pub struct SceneRegistry(Arc<RwLock<HashMap<SceneId, Arc<Scene>>>>);
impl SceneRegistry {
    pub fn register(&self, id: SceneId, scene: Scene) -> Result<(), RenderError> {
        scene.validate().map_err(|e| RenderError {
            code: RenderErrorCode::InvalidScene,
            message: e.to_string(),
        })?;
        self.0
            .write()
            .map_err(|_| internal("scene registry poisoned"))?
            .insert(id, Arc::new(scene));
        Ok(())
    }
    pub fn get(&self, id: &SceneId) -> Result<Arc<Scene>, RenderError> {
        self.0
            .read()
            .map_err(|_| internal("scene registry poisoned"))?
            .get(id)
            .cloned()
            .ok_or_else(|| RenderError {
                code: RenderErrorCode::SceneUnavailable,
                message: "scene id is not registered".into(),
            })
    }
    pub fn remove(&self, id: &SceneId) -> Result<bool, RenderError> {
        Ok(self
            .0
            .write()
            .map_err(|_| internal("scene registry poisoned"))?
            .remove(id)
            .is_some())
    }
}

fn internal(message: &str) -> RenderError {
    RenderError {
        code: RenderErrorCode::InternalError,
        message: message.into(),
    }
}

/// Owned completion data for an accepted job. Beauty is denoised when requested.
pub struct RenderOutput {
    pub aovs: Aovs,
    pub beauty: Vec<[f32; 4]>,
}

/// An event and, only on `Completed`, the complete owned result.
pub struct JobMessage {
    pub event: RenderEvent,
    pub output: Option<RenderOutput>,
}

struct ActiveJob {
    token: CancellationToken,
    worker: Option<JoinHandle<()>>,
}

/// Internal asynchronous runtime API. Each accepted request owns a worker and channel.
pub struct RenderJobManager {
    scenes: SceneRegistry,
    jobs: Arc<Mutex<HashMap<RenderId, ActiveJob>>>,
}

impl RenderJobManager {
    pub fn new(scenes: SceneRegistry) -> Self {
        Self {
            scenes,
            jobs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Resolves the scene before spawning and returns immediately with an owned event receiver.
    pub fn submit(
        &self,
        request: RenderRequest,
    ) -> Result<mpsc::Receiver<JobMessage>, RenderError> {
        let scene = self.scenes.get(&request.scene_id)?;
        let token = CancellationToken::new();
        let (tx, rx) = mpsc::channel();
        let mut jobs = self
            .jobs
            .lock()
            .map_err(|_| internal("job registry poisoned"))?;
        if jobs.contains_key(&request.render_id) {
            return Err(RenderError {
                code: RenderErrorCode::InvalidRequest,
                message: "render id already exists".into(),
            });
        }
        let worker_token = token.clone();
        let render_id = request.render_id.clone();
        let worker = thread::Builder::new()
            .name(format!("render-{}", request.render_id.0))
            .spawn(move || {
                let id = request.render_id.clone();
                let _ = tx.send(JobMessage {
                    event: RenderEvent::Accepted {
                        render_id: id.clone(),
                    },
                    output: None,
                });
                let mut renderer = EngineMockRenderer;
                let rendered = renderer.render_controlled(
                    &scene,
                    &request,
                    &worker_token,
                    &mut |p: EngineProgress| {
                        let _ = tx.send(JobMessage {
                            event: RenderEvent::Progress {
                                render_id: p.render_id,
                                progress: RenderProgress {
                                    fraction: p.fraction,
                                    completed_units: p.completed_units,
                                    total_units: p.total_units,
                                },
                            },
                            output: None,
                        });
                    },
                );
                match rendered {
                    Ok(aovs) => {
                        let expected = (aovs.width as usize).checked_mul(aovs.height as usize);
                        let valid_aovs = expected.is_some_and(|count| {
                            count > 0
                                && aovs.beauty.len() == count
                                && aovs.albedo.len() == count
                                && aovs.normal.len() == count
                                && aovs
                                    .beauty
                                    .iter()
                                    .chain(&aovs.albedo)
                                    .chain(&aovs.normal)
                                    .flatten()
                                    .all(|value| value.is_finite())
                        });
                        if !valid_aovs {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Failed {
                                    render_id: id,
                                    error: RenderError {
                                        code: RenderErrorCode::RenderFailure,
                                        message: "renderer produced invalid AOV buffers".into(),
                                    },
                                },
                                output: None,
                            });
                            return;
                        }
                        if worker_token.is_cancelled() {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Cancelled { render_id: id },
                                output: None,
                            });
                            return;
                        }
                        let beauty = if request.settings.denoise {
                            match MockDenoiser.denoise_checked(&aovs) {
                                Ok(pixels) => pixels,
                                Err(error) => {
                                    let _ = tx.send(JobMessage {
                                        event: RenderEvent::Failed {
                                            render_id: id,
                                            error: RenderError {
                                                code: RenderErrorCode::NeuralFailure,
                                                message: error.0,
                                            },
                                        },
                                        output: None,
                                    });
                                    return;
                                }
                            }
                        } else {
                            aovs.beauty.clone()
                        };
                        if beauty.len() != aovs.beauty.len()
                            || beauty.iter().flatten().any(|v| !v.is_finite())
                        {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Failed {
                                    render_id: id,
                                    error: RenderError {
                                        code: RenderErrorCode::NeuralFailure,
                                        message: "invalid beauty output".into(),
                                    },
                                },
                                output: None,
                            });
                        } else if worker_token.is_cancelled() {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Cancelled { render_id: id },
                                output: None,
                            });
                        } else {
                            let _ = tx.send(JobMessage {
                                event: RenderEvent::Completed { render_id: id },
                                output: Some(RenderOutput { aovs, beauty }),
                            });
                        }
                    }
                    Err(error)
                        if worker_token.is_cancelled()
                            && error.code == RenderErrorCode::InternalError =>
                    {
                        let _ = tx.send(JobMessage {
                            event: RenderEvent::Cancelled { render_id: id },
                            output: None,
                        });
                    }
                    Err(error) => {
                        let _ = tx.send(JobMessage {
                            event: RenderEvent::Failed {
                                render_id: id,
                                error,
                            },
                            output: None,
                        });
                    }
                }
            })
            .map_err(|e| internal(&format!("could not spawn render worker: {e}")))?;
        jobs.insert(
            render_id,
            ActiveJob {
                token,
                worker: Some(worker),
            },
        );
        Ok(rx)
    }

    /// Signals the matching token without waiting for worker completion.
    pub fn cancel(&self, id: &RenderId) -> Result<(), RenderError> {
        let jobs = self
            .jobs
            .lock()
            .map_err(|_| internal("job registry poisoned"))?;
        let job = jobs.get(id).ok_or_else(|| RenderError {
            code: RenderErrorCode::InvalidRequest,
            message: "render id is not active".into(),
        })?;
        job.token.cancel();
        Ok(())
    }

    /// Waits for all workers after signalling cancellation. No mutex is held during joins.
    pub fn shutdown(&self) -> Result<(), RenderError> {
        let workers = {
            let mut jobs = self
                .jobs
                .lock()
                .map_err(|_| internal("job registry poisoned"))?;
            jobs.values().for_each(|job| job.token.cancel());
            jobs.drain()
                .filter_map(|(_, mut job)| job.worker.take())
                .collect::<Vec<_>>()
        };
        for worker in workers {
            worker
                .join()
                .map_err(|_| internal("render worker panicked"))?;
        }
        Ok(())
    }
}

impl Drop for RenderJobManager {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Legacy synchronous protocol adapter. Its `start` remains blocking.
pub struct MockRenderer {
    jobs: RenderJobManager,
}
impl Default for MockRenderer {
    fn default() -> Self {
        Self {
            jobs: RenderJobManager::new(SceneRegistry::default()),
        }
    }
}
impl MockRenderer {
    pub fn with_scenes(scenes: SceneRegistry) -> Self {
        Self {
            jobs: RenderJobManager::new(scenes),
        }
    }
}
impl RendererBackend for MockRenderer {
    fn start(
        &mut self,
        request: RenderRequest,
        emit: &mut dyn FnMut(RenderEvent),
    ) -> Result<(), RenderError> {
        let events = self.jobs.submit(request)?;
        for message in events {
            let terminal = matches!(
                message.event,
                RenderEvent::Completed { .. }
                    | RenderEvent::Cancelled { .. }
                    | RenderEvent::Failed { .. }
            );
            emit(message.event);
            if terminal {
                return Ok(());
            }
        }
        Ok(())
    }
    fn cancel(&mut self, render_id: &RenderId) -> Result<(), RenderError> {
        self.jobs.cancel(render_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::RenderSettings;
    use scene_graph::contracts::CameraId;

    fn request(id: &str, scene_id: &str, denoise: bool, width: u32, height: u32) -> RenderRequest {
        RenderRequest {
            render_id: RenderId(id.into()),
            scene_id: SceneId(scene_id.into()),
            camera_id: CameraId("camera".into()),
            settings: RenderSettings {
                width,
                height,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise,
                upscale: false,
            },
        }
    }

    #[test]
    fn registry_requires_explicit_valid_scene() {
        let registry = SceneRegistry::default();
        let id = SceneId("room".into());
        assert!(matches!(
            registry.get(&id),
            Err(RenderError {
                code: RenderErrorCode::SceneUnavailable,
                ..
            })
        ));
        registry.register(id.clone(), Scene::cornell()).unwrap();
        assert!(registry.get(&id).is_ok());
        assert!(registry.remove(&id).unwrap());
    }

    #[test]
    fn manager_runs_complete_pipeline_with_and_without_denoising() {
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("room".into()), Scene::cornell())
            .unwrap();
        let manager = RenderJobManager::new(scenes);
        for (id, denoise) in [("raw", false), ("clean", true)] {
            let rx = manager.submit(request(id, "room", denoise, 4, 3)).unwrap();
            let mut progress = 0;
            let mut terminal = 0;
            let mut output = None;
            for msg in rx {
                match msg.event {
                    RenderEvent::Progress {
                        render_id,
                        progress: p,
                    } => {
                        assert_eq!(render_id, RenderId(id.into()));
                        assert!((0.0..=1.0).contains(&p.fraction));
                        progress += 1;
                    }
                    RenderEvent::Completed { .. } => {
                        terminal += 1;
                        output = msg.output;
                        break;
                    }
                    RenderEvent::Failed { error, .. } => panic!("{error:?}"),
                    _ => {}
                }
            }
            assert!(progress > 0);
            assert_eq!(terminal, 1);
            let output = output.unwrap();
            assert_eq!(output.aovs.beauty.len(), 12);
            assert_eq!(output.beauty, output.aovs.beauty);
        }
        manager.shutdown().unwrap();
    }

    #[test]
    fn manager_rejects_missing_and_duplicate_ids() {
        let manager = RenderJobManager::new(SceneRegistry::default());
        assert!(matches!(
            manager.submit(request("missing", "absent", false, 1, 1)),
            Err(RenderError {
                code: RenderErrorCode::SceneUnavailable,
                ..
            })
        ));
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("s".into()), Scene::cornell())
            .unwrap();
        let manager = RenderJobManager::new(scenes);
        let _rx = manager.submit(request("same", "s", false, 1, 1)).unwrap();
        assert!(matches!(
            manager.submit(request("same", "s", false, 1, 1)),
            Err(RenderError {
                code: RenderErrorCode::InvalidRequest,
                ..
            })
        ));
        manager.shutdown().unwrap();
    }

    #[test]
    fn manager_cancel_during_work_discards_output_and_finishes_once() {
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("s".into()), Scene::cornell())
            .unwrap();
        let manager = RenderJobManager::new(scenes);
        // A tall, narrow image gives the receiver a deterministic progress boundary
        // at which it can signal the token while the row-based renderer is active.
        let rx = manager
            .submit(request("cancel", "s", false, 1, 200_000))
            .unwrap();
        let mut saw_progress = false;
        let mut terminal = 0;
        let mut output = false;
        for msg in rx {
            match msg.event {
                RenderEvent::Progress { .. } if !saw_progress => {
                    saw_progress = true;
                    manager.cancel(&RenderId("cancel".into())).unwrap();
                }
                RenderEvent::Completed { .. } => {
                    terminal += 1;
                    output = msg.output.is_some();
                    break;
                }
                RenderEvent::Cancelled { .. } | RenderEvent::Failed { .. } => {
                    terminal += 1;
                    output = msg.output.is_some();
                    break;
                }
                _ => {}
            }
        }
        assert!(saw_progress);
        assert_eq!(terminal, 1);
        assert!(!output);
        manager.shutdown().unwrap();
    }

    #[test]
    fn legacy_start_is_synchronous_and_emits_one_terminal() {
        let scenes = SceneRegistry::default();
        scenes
            .register(SceneId("s".into()), Scene::cornell())
            .unwrap();
        let mut renderer = MockRenderer::with_scenes(scenes);
        let mut events = Vec::new();
        renderer
            .start(request("legacy", "s", false, 2, 2), &mut |e| events.push(e))
            .unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(
                    e,
                    RenderEvent::Completed { .. }
                        | RenderEvent::Cancelled { .. }
                        | RenderEvent::Failed { .. }
                ))
                .count(),
            1
        );
    }
}
