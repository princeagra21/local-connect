# Local Connect 0.1.8 Portable kaise use karein

[Local Connect](https://github.com/princeagra21/local-connect) ek open-source Windows remote desktop app hai. Iska source [MIT license](LICENSE) ke saath milta hai. Source se build banaane ke liye [Windows build guide](https://github.com/princeagra21/local-connect/blob/main/docs/BUILDING.md) dekhein.

**Ye Windows x64 ka unsigned test version hai.** Dono PCs par WebView2 chahiye. Test account aur sample files use karein. Agar Windows app chalane se rokta hai, apne IT admin se verify karayein.

## App kholte hi doosre PC dekhein

1. Dono PCs par purani copy ko tray se **Quit app** karein. ZIP extract karke **Local-Connect-Portable.exe** ek fixed folder se kholein. Title mein **Portable 0.1.8** check karein. Usi Windows user ke purane portable devices aur ID milenge. Installed app ki ID alag hai.
2. **Jis PC ki screen dekhni hai** us par Private LAN apne aap chalu hoga. Agar trusted office network ko Windows Public dikhata hai, to **Trust & remember** ek baar chunein. App us LAN par PC ka naam, ID aur pairing requests ke liye address share karegi. Public hotspot par ye permission na dein. Windows permission maange to sirf apne trusted network par office policy ke mutabik faisla karein. App firewall ki settings nahi badalti.
3. **Jis PC se control karna hai** us par Devices khula rakhein. Doosra PC jab Local Connect ka jawab dega, tab uska naam, ID aur IP **Nearby** mein apne aap aayega. Naam na mile to ID dekhein. **My ID** se doosre PC ki ID milayein aur **Pair** chunein. Iske liye controller par incoming permission ki zaroorat nahi hai.
4. Dono screens par 8 digits milayein. Alag code ya anjaan request par **Deny** karein. Agar aapki hi request hai aur code same hai, to controller par **Codes match** aur doosre PC par **Allow future access** chunein. 60 seconds ke andar ye dono chunaav karein.
5. Saved PC ki **Online** row par double-click karein. Agar pehle se paired PC naye IP par **Nearby** dikhe to bhi double-click kar sakte hain. App uski pehle se verified identity check karegi. Naya pairing approval sirf pehli baar ya access revoke hone ke baad chahiye.

## Device list kaise padhein

- **Nearby** mein **Pair** wale PC ne Local Connect ka jawab diya hai. Naam aur IP se pehchaan pakki nahi hoti. ID aur code dono screens par milayein.
- **On your network** mein Windows ki local list dikhti hai. LAN cable aur Wi-Fi ek doosre se jud sakte hain. IP ke saath dikhne wala Ethernet ya Wi-Fi is PC ka raasta hai. Doosri taraf Wi-Fi bhi ho sakta hai.
- **Check** us address par sirf Local Connect ka jawab dekhta hai. Agar jawab nahi aata to doosre PC par app kholein, **My ID** mein **Listening** dekhein. Jab app ka jawab milega, computer **Nearby** ya **Saved** mein aa jayega.
- **Hyper-V** mein Windows ke listed virtual addresses dikhte hain. Naam na milne par IP se pehchanein. Permanent entry ya purani entry se VM ka chalna confirm nahi hota. WSL aur Docker ke internal switches is list mein nahi aate.
- **Other devices** mein naam ke hisaab se kuch phone aur doosre devices dikhte hain. Naam ke aadhar par andaaza kabhi galat ho sakta hai. App ko jawab mile to koi bhi PC **Nearby** mein aa sakta hai.
- Router ka login nahi chahiye. Devices khula ho to list lagbhag har 10 second mein update hoti hai. Trusted Ethernet aur Wi-Fi par /24 se /30 tak, app do minute mein adhiktam ek baar Windows ki list ko local ping se refresh karti hai. Bade LAN aur Hyper-V par Windows aur Local Connect ki discovery chalti hai. Guest isolation, firewall ya sleeping device se kuchh PCs chhoot sakte hain.
- **Settings → Find nearby PCs automatically** band karne par list aur automatic refresh ruk jaate hain. Kisi computer se apne aap pairing nahi hogi.

## Agli baar

Dono taraf app kholna hi kaafi hai jab LAN aur Windows permission wahi hain. Isi LAN par router IP badal de tab bhi pehle ka selection chalega. Firewall ke app rules poore EXE path par ho sakte hain, isliye update karte waqt wahi folder aur file name rakhein. Naye LAN, profile ya subnet par alag permission lag sakti hai. Jis network ki pehchaan Windows nahi de pata, us par **Use once** sirf current session ke liye hai.

**Settings → Forget LAN** se yaad rakhi hui permission hata sakte hain. **Forget all remembered LANs** se purane disconnected networks bhi bhool jayenge. **Find nearby PCs automatically** off karne par manual search ab bhi chalegi. Doosron ko apne PC se judne se rokne ke liye **Pause incoming access** alag se chunein.

## Find PCs mein list khali hai

Aapka PC Ethernet cable par reh sakta hai aur laptop Wi-Fi par. Laptop par bhi Local Connect kholein. **My ID** mein **Wi-Fi** ke saamne **Listening** check karein. Wahi laptop ka IP bhi dikhega. **On your network** mein Windows ko dikhne wale doosre devices bhi aa sakte hain. **Nearby** mein sirf Local Connect se jawab dene wale PC aate hain.

Controller par **Add Device → Find PCs** mein apna Ethernet chunein. Agar pehli search khali hai to dialog khula rakhein. Automatic discovery chalu hai to der se aane wala laptop bhi dikh jayega.

**Find by IP** ke liye Device ID khali rakhein. Neeche **Local IP** mein doosre laptop ka Wi-Fi IPv4 likhein. Slash aur prefix na dalein. **Find by IP** dabayein. Ye sirf us address par Local Connect ko check karega. Koi pairing request abhi nahi jayegi. Reply aaye to list mein laptop ki ID milayein, row chunein aur **Continue** karein.

Doosra tareeka hai ki laptop se **My ID → ID + IP** copy karke **Device ID** mein paste karein. **Continue** chunein. QR 5 minute ya dialog band hone tak dikhta hai. 12-character ID uske baad bhi chalti hai.

Agar saved PC **Offline** hai to double-click karke **Reconnect** ka IP us PC ke **My ID** se milayein. Agar router ne IP badal diya hai to naya IP bharein aur **Connect** chunein.

## Kaam karte waqt

- Laptop signed in, awake aur unlocked hona chahiye. Us par app chalti rehni chahiye. App band karne ki jagah tray mein rakh sakte hain.
- Left edge ke beech mein chhote arrow par mouse rokein ya click karein. **Minimize** se apne PC par wapas aayein. Taskbar ya Devices mein **Show** se wahi session dobara kholein. **Esc** se menu band karein.
- **Ctrl + Alt + Shift + M** se minimize, **Ctrl + Alt + Shift + F** se full screen aur **Ctrl + Alt + Shift + Q** se disconnect karein. Dono PCs par 0.1.8 chalane se supported mouse pointers local speed par move kar sakte hain.
- Jis PC ko control kar rahe hain, us par **Sharing** ke paas ke dots ya label ko pakadkar screen par kahin bhi drag karein. Ye remote viewer se bhi move hota hai. Host par mouse ko label par rokne se doosre PC ka naam dikhega. **Stop** hamesha host par available hai.
- Session shuru hone ke baad File Explorer mein local drive se file chunein aur **Ctrl+C** karein. **Files ready** dikhne par doosre PC ke Explorer mein destination folder kholkar **Ctrl+V** karein. Doosri direction mein bhi yahi steps hain. Paste poora hone tak kuch aur copy na karein aur session khula rakhein.
- Ek baar mein 100 regular files aur total 2 GiB tak, ya 1 MiB tak text bhej sakte hain. Folders, links aur network drives support nahi hote. Dikkat aaye to pehle Downloads mein rakhi ek chhoti .txt file se check karein.
- Minimize karne par bhi clipboard aur file transfer chalte rehte hain. Dono computers par naya copy kiya hua data share ho sakta hai. Password, personal documents aur doosra sensitive data copy na karein.
- Laptop par **Stop** dabane se abhi ka connection band hota hai. Future access hatane ke liye **My ID → Who can access this computer → Revoke** chunein. Sirf trusted computer ko permission dein. Is permission se saamne wala signed-in user ke apps aur files use kar sakta hai.
- **Settings → Pause incoming access** se naye requests rukte hain. Portable app startup entry nahi banata. **Quit app** se app poori tarah band hoti hai.

## Smoothness aur transfer kaise check karein

Disconnect ke baad dono taraf **Settings → Last session** dekhein. Host par bheje gaye frames aur viewer par dikhaye gaye frames alag ginne hain. Screen ruki ho to app kam frames bhejti hai, isliye smoothness check karte waqt ek minute tak lagataar scroll karein. **Best 5 seconds** sirf sabse tez paanch seconds ka result hai. Resolution ya codec badalne par FPS ka hisaab phir shuru hota hai.

**Input sent** viewer par aur **Input accepted** host par batata hai ki session mein mouse click, wheel ya keyboard use hua. Host par iska matlab hai ki Windows ne input accept kiya. Sahi window mein result bhi check karein. Koi key ya typed text is report mein record nahi hota.

Text aur files ki ginti se pata chalta hai ki Local Connect ne kitna data doosri taraf clipboard par rakh diya. File ka paste Explorer mein bhi check karein. Hyper-V khud bhi clipboard sync kar sakta hai. Sirf sample data ke saath test karein.

## Agar device nahi mil raha

- Dono par Local Connect 0.1.8 khula ho. **My ID** mein host ke physical network ke saamne **Listening** dekhein. **Settings → Pause incoming access** band ho. Sirf Hyper-V chalu hone se office PC nahi milega. VM ke liye uska alag Hyper-V network chunein.
- Cable aur Wi-Fi mix kar sakte hain. Dono devices ek hi private IPv4 subnet par hon. Misaal ke liye, 192.168.1.18/24 aur 192.168.1.42/24 ek subnet mein hain. Same internet hone par bhi guest Wi-Fi, client isolation ya alag VLAN se connection ruk sakta hai.
- **Find PCs** ko reply na mile to **ID + IP** try karein. Agar isse connection ban jaye to broadcast ya multicast filter ho sakta hai. **PC found** ke baad session fail ho to **Check firewall** mein dikhaya gaya poora EXE path, Windows profile aur UDP ports IT admin se check karayein. Installed app ya kisi doosre folder ke rule se ye copy cover hona zaroori nahi hai.
- Sirf trusted subnet ke liye IT policy ke mutabik rule check karein. UDP 47182 lookup ke liye hai. Session ka port aam taur par UDP 47181 hai. **Check firewall** mein actual port dekhein. mDNS ke liye UDP 5353 use ho sakta hai. Firewall band ya router port forward na karein.

**Locked** dikhe to saved PC par double-click karein. Wahin unlock karne par **Connect** dikhega. Agar doosre PC par Windows Remote Desktop pehle se enabled hai aur aapke paas sign-in permission hai, to **Open Remote Desktop** se Windows ki alag window kholein. PC aur certificate verify karke sirf Windows mein sign in karein. Windows Home par incoming RDP support nahi hai. Local Connect lock screen control nahi karta.

**Access removed** ke baad purani row remove karke dobara approval lein. Is build ka do alag physical office PCs par poora test abhi baaki hai.
