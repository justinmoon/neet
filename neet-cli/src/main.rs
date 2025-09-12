use neet::{
    audio::{AudioConfig, AudioContext},
    net,
    rtc::{handle_connection_with_audio_context, RtcConnection, RtcProtocol},
    NodeId,
};
use clap::Parser;
use dialoguer::Confirm;
use iroh::protocol::Router;
use tokio::task::JoinSet;
use tracing::{error, info, warn};
use anyhow::{anyhow, Result};
use nostr_sdk::prelude::*;

// Add new modules
mod key_storage;
mod nostr_client;
use key_storage::KeyStorage;
use nostr_client::NostrClient;

fn data_dir() -> std::path::PathBuf {
    // Check for environment variable first
    if let Ok(dir) = std::env::var("NEET_DATA_DIR") {
        return std::path::PathBuf::from(dir);
    }
    
    dirs::data_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap().join(".local/share"))
        .join("neet")
}

#[derive(Parser, Debug)]
#[command(about = "P2P calling via Nostr", long_about = None)]
struct Args {
    /// The audio input device to use.
    #[arg(short, long)]
    input_device: Option<String>,
    /// The audio output device to use.
    #[arg(short, long)]
    output_device: Option<String>,
    /// If set, audio processing and echo cancellation will be disabled.
    #[arg(long)]
    disable_processing: bool,
    /// Custom data directory (can also use NEET_DATA_DIR env var)
    #[arg(long, global = true)]
    data_dir: Option<std::path::PathBuf>,
    /// Password for key operations (insecure, for testing only)
    #[arg(long, global = true)]
    password: Option<String>,
    #[clap(subcommand)]
    command: Command,
}

#[derive(Debug, Parser)]
enum Command {
    // === NEW NOSTR COMMANDS ===
    
    /// Initialize identity (first run)
    Init {
        /// Import existing nsec
        #[arg(long)]
        nsec: Option<String>,
        
        /// Display name (optional)
        #[arg(long)]
        name: Option<String>,
    },
    
    /// Publish your contact info to Nostr
    Publish,
    
    /// Call someone by their npub
    Call { 
        /// Target npub
        npub: String,
    },
    
    /// Listen for incoming calls
    Listen {
        /// Auto-accept all calls
        #[arg(long)]
        auto_accept: bool,
    },
    
    /// Show your npub
    Whoami,
    
    // === COMBINED FLOW COMMANDS ===
    
    /// Publish and listen (complete receiver flow)
    ListenFlow {
        /// Private key (nsec)
        #[arg(long)]
        nsec: String,
        
        /// Auto-accept all calls
        #[arg(long)]
        auto_accept: bool,
    },
    
    /// Lookup and call (complete caller flow)  
    CallFlow {
        /// Private key (nsec)
        #[arg(long)]
        nsec: String,
        
        /// Target npub
        npub: String,
    },
    
    // === KEEP THESE EXISTING COMMANDS ===
    
    /// Accept calls from remote nodes (DEPRECATED - use 'listen')
    #[clap(hide = true)]
    Accept {
        #[clap(long)]
        many: bool,
        #[clap(long)]
        auto: bool,
    },
    
    /// Connect directly via NodeId (for testing/backwards compat)
    #[clap(hide = true)]
    Connect { node_id: Vec<NodeId> },
    
    /// Create a debug feedback loop
    Feedback { mode: Option<FeedbackMode> },
    
    /// List the available audio devices
    ListDevices,
}

#[derive(Debug, Clone, clap::ValueEnum, Default)]
enum FeedbackMode {
    #[default]
    Raw,
    Encoded,
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let args = Args::parse();
    
    // Override data dir if specified
    if let Some(ref dir) = args.data_dir {
        std::env::set_var("NEET_DATA_DIR", dir);
    }
    
    // Create data directory
    std::fs::create_dir_all(data_dir())?;
    
    let audio_config = AudioConfig {
        input_device: args.input_device,
        output_device: args.output_device,
        processing_enabled: !args.disable_processing,
    };
    
    match args.command {
        // === NEW COMMANDS ===
        
        Command::Init { nsec, name } => {
            let keys = if let Some(nsec) = nsec {
                Keys::parse(nsec)?
            } else {
                println!("Generating new Nostr keys...");
                Keys::generate()
            };
            
            let password = match &args.password {
                Some(p) => p.clone(),
                None => rpassword::prompt_password("Create password (min 8 chars): ")?,
            };
            if password.len() < 8 {
                return Err(anyhow!("Password must be at least 8 characters"));
            }
            
            let storage = KeyStorage::new(&data_dir());
            storage.save_encrypted(&keys, &password)?;
            
            println!("✓ Keys saved");
            println!("Your npub: {}", keys.public_key().to_bech32()?);
            println!("\nNext step: Run 'neet publish' to publish your contact info");
        }
        
        Command::Publish => {
            let storage = KeyStorage::new(&data_dir());
            if !storage.keys_exist() {
                return Err(anyhow!("No keys found. Run 'neet init' first"));
            }
            
            let password = match &args.password {
                Some(p) => p.clone(),
                None => rpassword::prompt_password("Enter password: ")?,
            };
            let keys = storage.load_encrypted(&password)?;
            
            println!("Starting Iroh endpoint...");
            let endpoint = net::bind_endpoint().await?;
            let node_addr = endpoint.node_addr().await?;
            
            println!("Publishing to Nostr...");
            let client = NostrClient::new(keys).await?;
            client.publish_contact(
                endpoint.node_id(),
                node_addr.direct_addresses.into_iter().collect(),
            ).await?;
            
            println!("✓ Published contact info to Nostr");
            println!("Your npub: {}", client.keys.public_key().to_bech32()?);
            endpoint.close().await;
        }
        
        Command::Call { npub } => {
            let storage = KeyStorage::new(&data_dir());
            if !storage.keys_exist() {
                return Err(anyhow!("No keys found. Run 'neet init' first"));
            }
            
            let password = match &args.password {
                Some(p) => p.clone(),
                None => rpassword::prompt_password("Enter password: ")?,
            };
            let keys = storage.load_encrypted(&password)?;
            
            let client = NostrClient::new(keys).await?;
            
            println!("Looking up {} on Nostr...", npub);
            let (node_id, addrs) = client.lookup_contact(&npub).await?;
            println!("✓ Found contact ({})", node_id.fmt_short());
            
            // Now use existing callme connection logic
            let endpoint = net::bind_endpoint().await?;
            let proto = RtcProtocol::new(endpoint);
            let audio_ctx = AudioContext::new(audio_config).await?;
            
            println!("Connecting...");
            let conn = proto.connect(node_id).await?;
            println!("✓ Connected! Call in progress...");
            
            handle_connection_with_audio_context(audio_ctx, conn).await?;
        }
        
        Command::Listen { auto_accept } => {
            let storage = KeyStorage::new(&data_dir());
            if !storage.keys_exist() {
                return Err(anyhow!("No keys found. Run 'neet init' first"));
            }
            
            let password = match &args.password {
                Some(p) => p.clone(),
                None => rpassword::prompt_password("Enter password: ")?,
            };
            let keys = storage.load_encrypted(&password)?;
            let npub = keys.public_key().to_bech32()?;
            
            // Start Iroh endpoint
            let endpoint = net::bind_endpoint().await?;
            let proto = RtcProtocol::new(endpoint.clone());
            let _router = Router::builder(endpoint.clone())
                .accept(RtcProtocol::ALPN, proto.clone())
                .spawn()
                .await?;
            
            println!("Listening for calls...");
            println!("Your npub: {}", npub);
            println!("Your node ID: {}", endpoint.node_id());
            
            let audio_ctx = AudioContext::new(audio_config).await?;
            
            while let Some(conn) = proto.accept().await? {
                let peer = conn.transport().remote_node_id()?.fmt_short();
                println!("\nIncoming call from {}", peer);
                
                let accept = if auto_accept {
                    true
                } else {
                    Confirm::new()
                        .with_prompt("Accept?")
                        .interact()?
                };
                
                if accept {
                    handle_connection(audio_ctx.clone(), conn).await;
                    if !auto_accept {
                        break; // Single call mode
                    }
                } else {
                    conn.transport().close(0u32.into(), b"rejected");
                }
            }
        }
        
        Command::Whoami => {
            let storage = KeyStorage::new(&data_dir());
            if !storage.keys_exist() {
                return Err(anyhow!("No keys found. Run 'neet init' first"));
            }
            
            let password = match &args.password {
                Some(p) => p.clone(),
                None => rpassword::prompt_password("Enter password: ")?,
            };
            let keys = storage.load_encrypted(&password)?;
            
            println!("Your npub: {}", keys.public_key().to_bech32()?);
        }
        
        // === COMBINED FLOW COMMANDS ===
        
        Command::ListenFlow { nsec, auto_accept } => {
            println!("Starting listen flow...");
            let keys = Keys::parse(nsec)?;
            println!("Your npub: {}", keys.public_key().to_bech32()?);
            
            // First, publish contact info
            println!("Publishing contact info to Nostr...");
            let endpoint = net::bind_endpoint().await?;
            let node_addr = endpoint.node_addr().await?;
            
            let client = NostrClient::new(keys.clone()).await?;
            client.publish_contact(
                endpoint.node_id(),
                node_addr.direct_addresses.into_iter().collect(),
            ).await?;
            
            println!("✓ Published contact info");
            
            // Then start listening
            println!("Now listening for calls...");
            let proto = RtcProtocol::new(endpoint.clone());
            let _router = Router::builder(endpoint.clone())
                .accept(RtcProtocol::ALPN, proto.clone())
                .spawn()
                .await?;
            
            println!("Your node ID: {}", endpoint.node_id());
            let audio_ctx = AudioContext::new(audio_config).await?;
            
            while let Some(conn) = proto.accept().await? {
                let peer = conn.transport().remote_node_id()?.fmt_short();
                println!("\\nIncoming call from {}", peer);
                
                let accept = if auto_accept {
                    true
                } else {
                    Confirm::new()
                        .with_prompt("Accept?")
                        .interact()?
                };
                
                if accept {
                    handle_connection(audio_ctx.clone(), conn).await;
                    if !auto_accept {
                        break;
                    }
                } else {
                    conn.transport().close(0u32.into(), b"rejected");
                }
            }
        }
        
        Command::CallFlow { nsec, npub } => {
            println!("Starting call flow...");
            let keys = Keys::parse(nsec)?;
            println!("Your npub: {}", keys.public_key().to_bech32()?);
            
            let client = NostrClient::new(keys).await?;
            
            println!("Looking up {} on Nostr...", npub);
            let (node_id, _addrs) = client.lookup_contact(&npub).await?;
            println!("✓ Found contact ({})", node_id.fmt_short());
            
            // Connect and call
            let endpoint = net::bind_endpoint().await?;
            let proto = RtcProtocol::new(endpoint);
            let audio_ctx = AudioContext::new(audio_config).await?;
            
            println!("Connecting...");
            let conn = proto.connect(node_id).await?;
            println!("✓ Connected! Call in progress...");
            
            handle_connection_with_audio_context(audio_ctx, conn).await?;
        }
        
        // === KEEP EXISTING COMMANDS (they still work!) ===
        
        Command::Accept { many, auto } => {
            // This is the original callme code - keep it working
            let endpoint = net::bind_endpoint().await?;
            let proto = RtcProtocol::new(endpoint.clone());
            let _router = Router::builder(endpoint.clone())
                .accept(RtcProtocol::ALPN, proto.clone())
                .spawn()
                .await?;

            println!("our node id:\n{}", endpoint.node_id());

            let audio_ctx = AudioContext::new(audio_config).await?;

            while let Some(conn) = proto.accept().await? {
                if !many {
                    handle_connection(audio_ctx, conn).await;
                    break;
                } else {
                    let peer = conn.transport().remote_node_id()?.fmt_short();
                    let accept = auto || Confirm::new()
                        .with_prompt(format!("Incoming call from {peer}. Accept?"))
                        .interact()?;
                    if accept {
                        n0_future::task::spawn(handle_connection(audio_ctx.clone(), conn));
                    } else {
                        info!("reject connection from {peer}");
                        conn.transport().close(0u32.into(), b"bye");
                    }
                }
            }
        }
        
        Command::Connect { node_id } => {
            // Original direct connection - useful for testing
            let endpoint = net::bind_endpoint().await?;
            let proto = RtcProtocol::new(endpoint);
            let audio_ctx = AudioContext::new(audio_config).await?;

            let mut join_set = JoinSet::new();

            for node_id in node_id {
                info!("connecting to {}", node_id.fmt_short());
                let audio_ctx = audio_ctx.clone();
                let proto = proto.clone();
                join_set.spawn(async move {
                    let fut = async {
                        let conn = proto.connect(node_id).await?;
                        info!("established connection to {}", node_id.fmt_short());
                        handle_connection(audio_ctx, conn).await;
                        anyhow::Ok(())
                    };
                    (node_id, fut.await)
                });
            }

            while let Some(res) = join_set.join_next().await {
                let (node_id, res) = res.expect("task panicked");
                if let Err(err) = res {
                    warn!("failed to connect to {}: {err:?}", node_id.fmt_short())
                }
            }
        }
        
        Command::Feedback { mode } => {
            // Keep this exactly as-is, it's useful for testing
            let ctx = AudioContext::new(audio_config).await?;
            let mode = mode.unwrap_or_default();
            println!("start feedback loop for 5 seconds (mode {mode:?})");
            match mode {
                FeedbackMode::Raw => ctx.feedback_raw().await?,
                FeedbackMode::Encoded => ctx.feedback_encoded().await?,
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            println!("closing");
        }
        
        Command::ListDevices => {
            // Keep exactly as-is
            let devices = AudioContext::list_devices().await?;
            println!("{devices:?}");
        }
    }
    
    Ok(())
}

// Keep the existing handle_connection function
async fn handle_connection(audio_ctx: AudioContext, conn: RtcConnection) {
    let peer = conn.transport().remote_node_id().unwrap().fmt_short();
    if let Err(err) = handle_connection_with_audio_context(audio_ctx, conn).await {
        error!("connection from {peer} closed with error: {err:?}")
    } else {
        info!("connection from {peer} closed")
    }
}