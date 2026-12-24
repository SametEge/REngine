//! Packets of one encrypted connection, moved by a thread so that a test can look at every
//! single one and answer whenever it wants.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use rengine_collab::{
    client::HEARTBEAT,
    message::MAX_MESSAGE,
    wire::{Packet, Receiver, Sealed, Sender, WireError},
};
use tokio::{
    net::TcpStream,
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::{sleep, timeout},
};

use super::PATIENCE;

/// End of a connection that the test holds. Dropping it ends the connection after the last
/// message.
pub struct Line {
    orders: UnboundedSender<Packet>,
    packets: mpsc::Receiver<Packet>,
    deaf: Arc<AtomicBool>,
    broken: Arc<AtomicBool>,
}

/// The connection ended, and everything that arrived before was read.
pub struct Over;

impl Line {
    /// Open a connection on a thread of its own. Returns after the handshake. The sign of
    /// life follows every pause after the first own message, because silence would count as
    /// a lost connection.
    pub fn run(
        open: impl AsyncFnOnce() -> Result<(TcpStream, Sealed), WireError> + Send + 'static,
        sign: Option<Vec<u8>>,
    ) -> Result<Self, WireError> {
        let (orders, waiting) = unbounded_channel();
        let (deliver, packets) = mpsc::channel();
        let (ready, answer) = mpsc::channel();
        let deaf = Arc::new(AtomicBool::new(false));
        let broken = Arc::new(AtomicBool::new(false));
        let line = Self {
            orders,
            packets,
            deaf: deaf.clone(),
            broken: broken.clone(),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        thread::spawn(move || {
            runtime.block_on(async {
                let open = timeout(PATIENCE, open()).await;
                let (stream, sealed) = match open.unwrap_or(Err(WireError::Closed)) {
                    Ok(open) => open,
                    Err(why) => {
                        let _ = ready.send(Err(why));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                let (read, write) = stream.into_split();
                let limit = Arc::new(MAX_MESSAGE.into());
                let mut receiver = Receiver::new(read, sealed.clone(), limit);
                let sender = Sender::new(write, sealed);
                let hear = async {
                    loop {
                        while deaf.load(Ordering::Relaxed) {
                            sleep(Duration::from_millis(2)).await;
                        }
                        let Ok(packet) = receiver.next().await else {
                            return;
                        };
                        // After the drop of this end nobody is interested, but reading goes
                        // on until everything was sent.
                        let _ = deliver.send(packet);
                    }
                };
                tokio::select! {
                    () = hear => {}
                    () = speak(sender, waiting, sign, &broken) => {}
                }
            });
        });
        answer.recv().unwrap_or(Err(WireError::Closed))?;
        Ok(line)
    }

    /// Send a packet. After the end of the connection this does nothing.
    pub fn send(&self, packet: Packet) {
        let _ = self.orders.send(packet);
    }

    /// Next packet, if one arrives soon.
    pub fn receive(&self, patience: Duration) -> Result<Option<Packet>, Over> {
        match self.packets.recv_timeout(patience) {
            Ok(packet) => Ok(Some(packet)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Over),
        }
    }

    /// Stop or continue reading, like a connection that cannot keep up. The packet that is
    /// already expected still arrives.
    pub fn deafen(&self, deaf: bool) {
        self.deaf.store(deaf, Ordering::Relaxed);
    }

    /// The other side no longer accepts anything.
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }
}

async fn speak(
    mut sender: Sender<tokio::net::tcp::OwnedWriteHalf>,
    mut waiting: UnboundedReceiver<Packet>,
    sign: Option<Vec<u8>>,
    broken: &AtomicBool,
) {
    let mut greeted = false;
    loop {
        let order = tokio::select! {
            order = waiting.recv() => order,
            () = sleep(HEARTBEAT), if greeted => sign.clone().map(Packet::Message),
        };
        let Some(order) = order else {
            // Closing with unread data would discard what is still on its way.
            sender.close().await;
            sleep(Duration::from_millis(300)).await;
            return;
        };
        greeted = sign.is_some();
        let sent = match order {
            Packet::Message(data) => sender.message(&data).await,
            Packet::File {
                digest,
                offset,
                data,
            } => sender.file(&digest, offset, &data).await,
        };
        if sent.is_err() {
            broken.store(true, Ordering::Relaxed);
            // The last words of the other side can still be on their way.
            while waiting.recv().await.is_some() {}
            return;
        }
    }
}
