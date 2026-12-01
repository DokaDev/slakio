//! The adapter's files and pictures: a download, one told to stop, a picture, the workspace's
//! own emoji, each on a task of its own, within the adapter's limits ([`DOWNLOADS_MAX`],
//! [`PICTURES_MAX`], [`PREVIEWS_MAX`]).

use super::{DOWNLOADS_MAX, InFlight, PICTURES_MAX, PREVIEWS_MAX, answer, spawn_once};
use crate::client::Client;
use crate::error::SlackError;
use slakio_core::backend::{Command, Envelope, Event, Generation};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};

/// Read the picture at `source` (at most `max` bytes, and never more than
/// [`slakio_core::images::BYTES_MAX`]) on a task of its own, unless [`PICTURES_MAX`] are on
/// their way already (answered `Busy` then). `false` when the UI is gone.
async fn picture(
    tasks: &mut JoinSet<()>,
    pictures: &mut Vec<(InFlight, bool)>,
    (client, tx): (Arc<Client>, mpsc::Sender<Envelope>),
    id: Generation,
    (source, max, list): (slakio_core::images::Source, u64, bool),
) -> bool {
    pictures.retain(|(p, _)| !p.task.is_finished());
    let preview = matches!(source, slakio_core::images::Source::Thumb(_));
    let previews = pictures.iter().filter(|(_, p)| *p).count();
    // Photos and emoji (which may wait for the picture hosts' places) never take a preview's.
    let full =
        if preview { previews >= PREVIEWS_MAX } else { pictures.len() - previews >= PICTURES_MAX - PREVIEWS_MAX };
    if pictures.len() >= PICTURES_MAX || full {
        let (diag, kind) = (client.diag(), slakio_core::diag::Kind::of(&source));
        crate::shape::failed(diag, kind, &SlackError::Busy, &[("id", &diag.id(source.address()))]);
        let e = SlackError::Busy;
        return tx.send(Envelope::failed(id, e.kind(), e.detail())).await.is_ok();
    }
    let max = max.min(slakio_core::images::BYTES_MAX);
    let work =
        async move { crate::picture::picture(&client, &source, max, list).await.map(|bytes| Event::Image { bytes }) };
    pictures.push((spawn_once(tasks, tx, id, None, work), preview));
    true
}

/// A download on its way: its request, its task, and what tells it to stop.
pub(super) struct Downloading {
    id: Generation,
    task: AbortHandle,
    stop: watch::Sender<bool>,
}

/// A download asked for, one told to stop, a picture, or the workspace's own emoji. `false` when
/// the UI is gone.
pub(super) async fn downloads(
    tasks: &mut JoinSet<()>,
    (downloading, pictures): (&mut Vec<Downloading>, &mut Vec<(InFlight, bool)>),
    (client, tx): (Arc<Client>, mpsc::Sender<Envelope>),
    id: Generation,
    command: Command,
) -> bool {
    match command {
        Command::Download { file, dir, max } => download(tasks, downloading, (client, tx), id, (file, dir, max)).await,
        Command::Cancel { request } => cancel(downloading, &tx, id, request).await,
        Command::Image { source, max, list } => picture(tasks, pictures, (client, tx), id, (source, max, list)).await,
        // The workspace's own emoji ([`crate::emoji`]), on a task of its own.
        Command::Emoji => {
            spawn_once(tasks, tx, id, None, async move { crate::emoji::emoji(&client).await });
            true
        }
        // The other commands have arms of their own in `run`: none comes here.
        _ => true,
    }
}

/// Download `file` into `dir` (at most `max` bytes) on a task of its own, unless
/// [`DOWNLOADS_MAX`] are on their way already (answered `Busy` then). `false` when the UI is
/// gone.
async fn download(
    tasks: &mut JoinSet<()>,
    downloading: &mut Vec<Downloading>,
    (client, tx): (Arc<Client>, mpsc::Sender<Envelope>),
    id: Generation,
    (file, dir, max): (slakio_core::model::File, std::path::PathBuf, u64),
) -> bool {
    downloading.retain(|d| !d.task.is_finished());
    if downloading.len() >= DOWNLOADS_MAX {
        let e = SlackError::Busy;
        return tx.send(Envelope::failed(id, e.kind(), e.detail())).await.is_ok();
    }
    let (stop, cancel) = watch::channel(false);
    let task = tasks.spawn(async move {
        let told = tx.clone();
        let progress = |got, total| {
            // Progress ends nothing: when the UI is slow to read, some is not told.
            let event = Event::Progress { file: file.id.clone(), got, total };
            let _ = told.try_send(Envelope { generation: id, event });
        };
        let saved = crate::download::download(&client, &file, &dir, max, cancel, progress).await;
        let done = saved.map(|(done, bytes)| Event::Downloaded {
            file: file.id.clone(),
            path: done.path,
            bytes,
            unmarked: done.unmarked,
        });
        answer(&tx, id, done).await;
    });
    downloading.push(Downloading { id, task, stop });
    true
}

/// Cancel `request` (`id`): the download it names is told to stop when it is still on its way.
/// `false` when the UI is gone.
async fn cancel(
    downloading: &mut Vec<Downloading>,
    tx: &mpsc::Sender<Envelope>,
    id: Generation,
    request: Generation,
) -> bool {
    downloading.retain(|d| !d.task.is_finished());
    let stopping = downloading.iter().find(|d| d.id == request).is_some_and(|d| d.stop.send(true).is_ok());
    tx.send(Envelope { generation: id, event: Event::Cancelled { request, stopping } }).await.is_ok()
}
