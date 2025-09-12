use anyhow::{anyhow, Result};
use nostr_sdk::prelude::*;
use neet::NodeId;
use serde_json::Value;
use std::net::SocketAddr;
use std::str::FromStr;

pub struct NostrClient {
    pub keys: Keys,
    client: Client,
}

impl NostrClient {
    pub async fn new(keys: Keys) -> Result<Self> {
        let client = Client::new(keys.clone());
        
        // Add default relays
        client.add_relay("wss://relay.damus.io").await?;
        client.add_relay("wss://nos.lol").await?;
        client.connect().await;
        
        Ok(Self { keys, client })
    }
    
    pub async fn publish_contact(&self, node_id: NodeId, addrs: Vec<SocketAddr>) -> Result<()> {
        let neet_data = serde_json::json!({
            "version": "0.1.0",
            "iroh": {
                "node_id": node_id.to_string(),
                "addrs": addrs.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            },
        });
        
        println!("Publishing NEET data: {}", serde_json::to_string_pretty(&neet_data)?);
        
        let metadata = Metadata::new()
            .custom_field("neet", neet_data);
        
        let event_id = self.client.set_metadata(&metadata).await?;
        println!("Published metadata event: {:?}", event_id);
        
        Ok(())
    }
    
    pub async fn lookup_contact(&self, npub: &str) -> Result<(NodeId, Vec<SocketAddr>)> {
        println!("Looking up contact: {}", npub);
        let pubkey = PublicKey::from_bech32(npub)?;
        println!("Parsed pubkey: {}", pubkey.to_hex());
        
        let filter = Filter::new()
            .author(pubkey)
            .kind(Kind::Metadata)
            .limit(1);
        
        println!("Fetching events with filter...");
        let events = self.client.fetch_events(vec![filter], None).await?;
        println!("Found {} events", events.len());
        
        if let Some(event) = events.first() {
            println!("Event content: {}", event.content);
            let metadata: Value = serde_json::from_str(&event.content)?;
            
            if let Some(neet) = metadata.get("neet") {
                println!("Found NEET data: {}", serde_json::to_string_pretty(&neet)?);
                let node_id = NodeId::from_str(
                    neet["iroh"]["node_id"]
                        .as_str()
                        .ok_or_else(|| anyhow!("No node_id in metadata"))?
                )?;
                
                let addrs = neet["iroh"]["addrs"]
                    .as_array()
                    .ok_or_else(|| anyhow!("No addrs in metadata"))?
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter_map(|s| s.parse::<SocketAddr>().ok())
                    .collect();
                
                println!("Extracted node_id: {}, addrs: {:?}", node_id, addrs);
                return Ok((node_id, addrs));
            } else {
                println!("No 'neet' field found in metadata");
            }
        } else {
            println!("No events found for this npub");
        }
        
        Err(anyhow!("Contact not found or no NEET data"))
    }
}