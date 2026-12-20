import React from 'react'
import ReactDOM from 'react-dom/client'
import App from './App'
import { DialogHost, Toaster } from './ui'
import './style.css'

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <DialogHost>
      <App />
      <Toaster />
    </DialogHost>
  </React.StrictMode>,
)
